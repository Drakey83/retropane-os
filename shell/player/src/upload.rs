//! The X51v's screen recordings sent to LegacySync over the link it
//! already holds (R842: kit os-0041; until now LegacySync took them only
//! when the card was a drive on the PC).
//!
//! Rule 0. ActiveSync had the PC pull files (its remote calls read the
//! device's files one call a block) over a link it had to be told to
//! hold; a phone's photo backup uploads in the background and starts
//! again from nothing when it is cut. Ours offers each finished recording
//! on the link the organizer already keeps; the PC answers with how much
//! it holds, so a cut link (the X51v undocked, Wi-Fi gone) goes on from
//! there, and a recording the PC has whole is never sent again. It
//! reads the card a bite at a time where the bytes lie and keeps nothing.

use rp_hublink::{Do, live};

use crate::live::Line;

/// The card's recordings, as this reads them.
pub trait Files {
    /// Each finished recording (its name, its size), the one being
    /// recorded left out.
    fn each(&mut self, f: &mut dyn FnMut(&[u8], u32));
    /// `out.len()` bytes of `name` from byte `at` read into `out`: how
    /// many (0: none, it is gone).
    fn read(&mut self, name: &[u8], at: u32, out: &mut [u8]) -> usize;
}

/// The longest name kept (`rp_today::rec::name`'s are 40).
pub const NAME: usize = 64;
/// Recordings known to be whole on the PC, kept by their names' hash (R1119:
/// 32 until 2026-12-25, the oldest let go for the newest: the card has 57,
/// so they were offered round and round for as long as the connection stood,
/// three folders listed for each, 43 ms a pass). Full, nothing more is
/// offered; never round again.
const KNOWN: usize = 512;
/// The recordings one look at the card's folders brings back.
const FOUND: usize = 16;

/// A file sent: a recording (`.rpcap`), or a game's demo or input tape (`rec-*.dem`, `rec-*.rpin`;
/// `rec-*.rpop`, an old program's: 2026-12-17: the PC plays a recording's game from them, and only the
/// recording came over the link).
#[must_use]
pub fn sent_kind(name: &[u8]) -> bool {
    let ends = |x: &[u8]| {
        name.len() >= x.len()
            && name[name.len() - x.len()..]
                .iter()
                .map(u8::to_ascii_lowercase)
                .eq(x.iter().copied())
    };
    let game = name.len() > 4 && name[..4].eq_ignore_ascii_case(b"rec-");
    ends(b".rpcap") || (game && (ends(b".dem") || ends(b".rpin") || ends(b".rpop")))
}
/// An offer the PC hasn't answered asked again after this long (ms).
const ASK_AGAIN_MS: u64 = 10_000;
/// The card looked at again for recordings after this long (ms) when it
/// had none to send (R1119: 30 s until 2026-12-25, three folders listed
/// each time; a recording just made is looked for at once, [`Upload::look`]).
const LOOK_AGAIN_MS: u64 = 600_000;
/// Bites sent in one pass at most (each [`live::BITE`]): the link's sound
/// and pages keep their turn.
const BITES: usize = 8;

/// FNV-1a of a name.
fn hash(b: &[u8]) -> u32 {
    b.iter().fold(0x811C_9DC5, |h, &c| {
        (h ^ u32::from(c)).wrapping_mul(0x0100_0193)
    })
}

/// What is being sent.
#[derive(Clone, Copy, Debug)]
pub struct Upload {
    link: u32,
    name: [u8; NAME],
    n: usize,
    size: u32,
    /// Offered at this time (ms), the PC's answer not in yet.
    asked: Option<u64>,
    /// Being sent from this byte.
    at: Option<u32>,
    /// Whole on the PC.
    known: [u32; KNOWN],
    known_n: usize,
    /// Found on the card and not offered yet, the next one last: name, its
    /// length, the file's size.
    found: [([u8; NAME], usize, u32); FOUND],
    found_n: usize,
    /// The card looked at again from this time (ms).
    look_at: u64,
    /// Recordings the PC took whole since this was last asked.
    sent: u32,
    /// A bite last went at this time (ms).
    moved: u64,
}

/// Bites that stopped for this long (the PC gone, music first, a pen down)
/// don't count as going (ms).
const GOING_MS: u64 = 2_000;

impl Default for Upload {
    fn default() -> Self {
        Self::new()
    }
}

impl Upload {
    /// Nothing offered yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            link: 0,
            name: [0; NAME],
            n: 0,
            size: 0,
            asked: None,
            at: None,
            known: [0; KNOWN],
            known_n: 0,
            found: [([0; NAME], 0, 0); FOUND],
            found_n: 0,
            look_at: 0,
            sent: 0,
            moved: 0,
        }
    }

    /// The recording being sent and how far (bytes of its size), if one is.
    #[must_use]
    pub fn sending(&self) -> Option<(&[u8], u32, u32)> {
        (self.n > 0).then(|| (&self.name[..self.n], self.at.unwrap_or(0), self.size))
    }

    /// Whether its bites are going now (R1151: the Wi-Fi radio is held
    /// awake for this alone. Held for [`Self::sending`], a recording picked
    /// but never answered, or waiting behind music, kept it from dozing for
    /// as long as Wi-Fi was on.)
    #[must_use]
    pub fn going(&self, now: u64) -> bool {
        self.n > 0 && self.at.is_some() && now.saturating_sub(self.moved) < GOING_MS
    }

    /// The card has a new recording: looked for at the next pass.
    pub const fn look(&mut self) {
        self.look_at = 0;
    }

    /// Another PC: what it has isn't known.
    pub const fn forget(&mut self) {
        (self.known_n, self.found_n, self.look_at) = (0, 0, 0);
        (self.n, self.at, self.asked) = (0, None, None);
    }

    /// Recordings the PC took whole since this was last asked.
    pub const fn taken(&mut self) -> u32 {
        core::mem::replace(&mut self.sent, 0)
    }

    fn known(&self, h: u32) -> bool {
        self.known[..self.known_n].contains(&h)
    }

    fn keep(&mut self, h: u32) {
        if !self.known(h) && self.known_n < KNOWN {
            self.known[self.known_n] = h;
            self.known_n += 1;
        }
    }

    /// A pass at `now` (ms): the PC's answer `have` taken (the organizer's
    /// [`crate::live::Live::take_have`]), the next recording offered, or
    /// bites of the one offered sent. (Its own frame: the bites' room.)
    #[inline(never)]
    pub fn step(
        &mut self,
        line: &mut impl Line,
        have: Option<u32>,
        files: &mut impl Files,
        now: u64,
    ) {
        let link = line.there();
        if link != self.link {
            // the same PC again (another: [`Self::forget`]): what it has
            // whole it still has; the one being sent offered again, and it
            // says how far that came
            (self.link, self.at, self.asked) = (link, None, None);
        }
        if link == 0 {
            return;
        }
        if let Some(h) = have
            && self.n > 0
        {
            self.asked = None;
            if h >= self.size {
                if self.at.is_some() {
                    self.sent += 1;
                }
                self.keep(hash(&self.name[..self.n]));
                (self.n, self.at) = (0, None);
            } else {
                self.at = Some(h);
            }
        }
        if self.n == 0 {
            self.offer(files, now);
        }
        if self.n > 0 && self.at.is_none() && self.asked.is_none() {
            self.ask_offer(line, now);
        }
        if let Some(t) = self.asked
            && now.saturating_sub(t) >= ASK_AGAIN_MS
        {
            self.ask_offer(line, now);
        }
        // (sent whole: the PC's answer ends it)
        if let Some(at) = self.at.filter(|&at| at < self.size) {
            // one read of the card a pass (a file's place found once),
            // sent a bite a line
            let mut b = [0u8; BITES * live::BITE];
            let want = ((self.size - at) as usize).min(b.len());
            let got = files.read(&self.name[..self.n], at, &mut b[..want]);
            if got == 0 {
                // gone from the card meanwhile: the next one
                (self.n, self.at, self.asked) = (0, None, None);
                return;
            }
            let mut sent = 0;
            while sent < got {
                let part = &b[sent..got.min(sent + live::BITE)];
                let mut w = [0u8; live::BITE.div_ceil(3) * 4];
                let Some(data) = live::words(part, &mut w) else {
                    break;
                };
                if !line.ask(&Do::Bit {
                    from: at + sent as u32,
                    data,
                }) {
                    break;
                }
                sent += part.len();
            }
            self.at = Some(at + sent as u32);
            if sent > 0 {
                self.moved = now;
            }
        }
    }

    /// The next recording the PC isn't known to have whole, the card's
    /// folders looked at only once those of the last look are through.
    fn offer(&mut self, files: &mut impl Files, now: u64) {
        if self.found_n == 0 && now >= self.look_at && self.known_n < KNOWN {
            let (known, found) = (&self.known[..self.known_n], &mut self.found);
            let mut n = 0;
            files.each(&mut |name, size| {
                if n < FOUND
                    && size > 0
                    && name.len() <= NAME
                    && sent_kind(name)
                    && !known.contains(&hash(name))
                {
                    let f = &mut found[n];
                    f.0[..name.len()].copy_from_slice(name);
                    (f.1, f.2) = (name.len(), size);
                    n += 1;
                }
            });
            // (in the card's order, though taken from the end: a game's
            // files before the recording that names them)
            found[..n].reverse();
            self.found_n = n;
            if n < FOUND {
                // that was all of them
                self.look_at = now + LOOK_AGAIN_MS;
            }
        }
        if let Some(k) = self.found_n.checked_sub(1) {
            self.found_n = k;
            (self.name, self.n, self.size) = self.found[k];
            (self.at, self.asked) = (None, None);
        }
    }

    /// The offer said (again), its spaces as `%20`.
    fn ask_offer(&mut self, line: &mut impl Line, now: u64) {
        let mut b = [0u8; NAME * 3];
        let mut k = 0;
        for &c in &self.name[..self.n] {
            let put: &[u8] = if c == b' ' {
                b"%20"
            } else {
                core::slice::from_ref(&c)
            };
            b[k..k + put.len()].copy_from_slice(put);
            k += put.len();
        }
        let Ok(name) = core::str::from_utf8(&b[..k]) else {
            // (not a name this can say: never offered again)
            self.keep(hash(&self.name[..self.n]));
            self.n = 0;
            return;
        };
        if line.ask(&Do::Rec {
            name,
            size: self.size,
        }) {
            self.asked = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hublink::Kind;
    use std::string::{String, ToString};
    use std::vec::Vec;

    /// 2026-12-17: a recording's game demo and input tape go too,
    /// nothing else does.
    #[test]
    fn a_recordings_game_files_are_sent_and_nothing_else() {
        for n in [
            "Screen Recording 1.rpcap",
            "rec-20261217-112230.dem",
            "REC-1-1.DEM",
            "rec-1.rpin",
            "rec-1.rpop",
        ] {
            assert!(sent_kind(n.as_bytes()), "{n}");
        }
        for n in [
            "args.txt", "c1a0.dem", "rec-.wav", "x.rpin", "rpcap", ".dem",
        ] {
            assert!(!sent_kind(n.as_bytes()), "{n}");
        }
    }

    /// The card: recordings by name.
    struct Card(Vec<(String, Vec<u8>)>);
    impl Files for Card {
        fn each(&mut self, f: &mut dyn FnMut(&[u8], u32)) {
            for (n, b) in &self.0 {
                f(n.as_bytes(), b.len() as u32);
            }
        }
        fn read(&mut self, name: &[u8], at: u32, out: &mut [u8]) -> usize {
            let Some((_, b)) = self.0.iter().find(|(n, _)| n.as_bytes() == name) else {
                return 0;
            };
            let from = (at as usize).min(b.len());
            let n = out.len().min(b.len() - from);
            out[..n].copy_from_slice(&b[from..from + n]);
            n
        }
    }

    /// The link: the lines asked, room for `room` a pass.
    struct Link {
        there: u32,
        lines: Vec<String>,
        room: usize,
    }
    impl Line for Link {
        fn there(&self) -> u32 {
            self.there
        }
        fn said(&mut self) -> Option<(Kind, &[u8])> {
            None
        }
        fn ask(&mut self, ask: &Do<'_>) -> bool {
            if self.room == 0 {
                return false;
            }
            self.room -= 1;
            let mut b = [0u8; rp_hublink::LINE];
            let n = ask.line(1, &mut b).unwrap();
            self.lines.push(
                core::str::from_utf8(&b[..n])
                    .unwrap()
                    .trim_end()
                    .to_string(),
            );
            true
        }
    }

    /// The PC's end: what it holds of each name, the file put together
    /// from the bits, and its answer to each line.
    #[derive(Default)]
    struct Pc {
        got: Vec<(String, Vec<u8>, u32)>,
        offered: Option<usize>,
    }
    impl Pc {
        fn hear(&mut self, lines: &mut Vec<String>) -> Option<u32> {
            let mut answer = None;
            for l in lines.drain(..) {
                match Do::read(&l).unwrap().1 {
                    Do::Rec { name, size } => {
                        let name = name.replace("%20", " ");
                        let k = match self.got.iter().position(|g| g.0 == name) {
                            Some(k) => k,
                            None => {
                                self.got.push((name, Vec::new(), size));
                                self.got.len() - 1
                            }
                        };
                        self.offered = Some(k);
                        answer = Some(self.got[k].1.len() as u32);
                    }
                    Do::Bit { from, data } => {
                        let g = &mut self.got[self.offered.unwrap()];
                        if from as usize != g.1.len() {
                            answer = Some(g.1.len() as u32);
                            continue;
                        }
                        g.1.extend(unwords(data));
                        if g.1.len() as u32 == g.2 {
                            answer = Some(g.2);
                        }
                    }
                    _ => {}
                }
            }
            answer
        }
    }

    fn unwords(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        assert!(live::unwords(s, |b| out.push(b)));
        out
    }

    fn rec(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    /// R1151: the radio is held awake while bites go, and let doze by a
    /// recording that waits: never answered, held behind music, the link
    /// gone.
    #[test]
    fn only_bites_that_go_hold_the_radio_awake() {
        let mut card = Card(vec![("Screen Recording 1.rpcap".into(), rec(90_000))]);
        let mut link = Link {
            there: 1,
            lines: Vec::new(),
            room: 9,
        };
        let mut up = Upload::new();
        up.step(&mut link, None, &mut card, 10_000);
        assert!(up.sending().is_some(), "picked and offered");
        assert!(!up.going(10_000), "never answered");
        up.step(&mut link, Some(0), &mut card, 10_100);
        assert!(up.going(10_100), "its bites go");
        assert!(up.going(10_100 + GOING_MS - 1), "a pass or two late");
        assert!(!up.going(10_100 + GOING_MS), "held: no pass for 2 s");
        link.room = 9;
        up.step(&mut link, None, &mut card, 60_000);
        assert!(up.going(60_000), "on again");
        link.there = 0;
        up.step(&mut link, None, &mut card, 60_050);
        assert!(!up.going(60_050), "the link gone");
        assert!(up.sending().is_some());
    }

    /// Two recordings sent whole, one after the other, the link cut half
    /// way through the first: it goes on from where the PC said it was,
    /// and neither is offered again once the PC has it.
    #[test]
    fn recordings_go_over_the_link_whole_and_a_cut_goes_on_from_where_it_was() {
        let a = rec(3000);
        let b = rec(1000);
        let mut card = Card(vec![
            ("Screen Recording 1.rpcap".into(), a.clone()),
            ("notes.txt".into(), rec(50)),
            ("Screen Recording 2.rpcap".into(), b.clone()),
        ]);
        let mut link = Link {
            there: 1,
            lines: Vec::new(),
            room: 4,
        };
        let mut up = Upload::new();
        let mut pc = Pc::default();
        let mut have = None;
        for t in 0..200u64 {
            if t == 2 {
                // undocked: the link gone, then another
                link.there = 0;
            }
            if t == 4 {
                link.there = 2;
            }
            link.room = 4;
            up.step(&mut link, have, &mut card, t * 20);
            have = pc.hear(&mut link.lines);
        }
        assert_eq!(
            pc.got.len(),
            2,
            "{:?}",
            pc.got.iter().map(|g| &g.0).collect::<Vec<_>>()
        );
        assert_eq!(pc.got[0].0, "Screen Recording 1.rpcap");
        assert!(pc.got[0].1 == a && pc.got[1].1 == b, "whole and the same");
        assert_eq!(up.taken(), 2);
        assert!(up.sending().is_none());
        // and nothing offered again
        for t in 200..400u64 {
            link.room = 4;
            up.step(&mut link, have, &mut card, t * 20);
            assert!(link.lines.is_empty(), "{:?}", link.lines);
            have = pc.hear(&mut link.lines);
        }
    }

    /// R1119: the card, 2026-12-25: 57 files, all on the PC. Each is offered
    /// once, the folders are looked at a few times, not once a file, and a
    /// connection made again asks nothing twice.
    #[test]
    fn a_card_full_of_recordings_is_gone_through_once() {
        struct Looks(Card, u32);
        impl Files for Looks {
            fn each(&mut self, f: &mut dyn FnMut(&[u8], u32)) {
                self.1 += 1;
                self.0.each(f);
            }
            fn read(&mut self, _: &[u8], _: u32, _: &mut [u8]) -> usize {
                panic!("the PC has them all");
            }
        }
        let names: Vec<String> = (0..57)
            .map(|k| std::format!("Screen Recording {k}.rpcap"))
            .collect();
        let mut card = Looks(Card(names.iter().map(|n| (n.clone(), rec(9))).collect()), 0);
        let mut link = Link {
            there: 1,
            lines: Vec::new(),
            room: 4,
        };
        let (mut up, mut said, mut have) = (Upload::new(), Vec::new(), None);
        for t in 0..400u64 {
            if t == 200 {
                link.there = 0;
            }
            if t == 210 {
                link.there = 2;
            }
            link.room = 4;
            up.step(&mut link, have, &mut card, t * 20);
            have = (!link.lines.is_empty()).then_some(9);
            said.append(&mut link.lines);
        }
        let want: Vec<String> = (0..57)
            .map(|k| std::format!("1 rec Screen%20Recording%20{k}.rpcap 9"))
            .collect();
        assert_eq!(said, want);
        assert!(card.1 <= 4, "{} looks", card.1);
        // another PC: all of them again
        up.forget();
        link.room = 4;
        up.step(&mut link, None, &mut card, 9_000);
        assert_eq!(link.lines, want[..1]);
    }

    /// An offer the line had no room for is made again, never waited on
    /// for good.
    #[test]
    fn an_offer_with_no_room_is_made_again() {
        let mut card = Card(vec![("Screen Recording 1.rpcap".into(), rec(9))]);
        let mut link = Link {
            there: 1,
            lines: Vec::new(),
            room: 0,
        };
        let mut up = Upload::new();
        up.step(&mut link, None, &mut card, 0);
        assert!(link.lines.is_empty());
        link.room = 1;
        up.step(&mut link, None, &mut card, 20);
        assert_eq!(link.lines, ["1 rec Screen%20Recording%201.rpcap 9"]);
    }

    /// A recording the PC already has whole is answered at once and never
    /// sent; with nothing to send the card is looked at only now and then.
    #[test]
    fn one_the_pc_has_is_not_sent_and_the_card_is_looked_at_seldom() {
        let mut card = Card(vec![("Screen Recording 1.rpcap".into(), rec(500))]);
        let mut link = Link {
            there: 1,
            lines: Vec::new(),
            room: 4,
        };
        let mut up = Upload::new();
        up.step(&mut link, None, &mut card, 0);
        assert_eq!(link.lines, ["1 rec Screen%20Recording%201.rpcap 500"]);
        link.lines.clear();
        up.step(&mut link, Some(500), &mut card, 20);
        assert!(link.lines.is_empty(), "{:?}", link.lines);
        assert_eq!(up.taken(), 0, "it was there already");
        // a new one turns up: offered at the next look, not before
        card.0.push(("Screen Recording 2.rpcap".into(), rec(10)));
        up.step(&mut link, None, &mut card, 40);
        assert!(link.lines.is_empty());
        up.step(&mut link, None, &mut card, 20 + LOOK_AGAIN_MS);
        assert_eq!(link.lines, ["1 rec Screen%20Recording%202.rpcap 10"]);
        link.lines.clear();
        up.step(&mut link, Some(10), &mut card, 40 + LOOK_AGAIN_MS);
        // one just made on the X51v: offered at once
        card.0.push(("Screen Recording 3.rpcap".into(), rec(10)));
        up.look();
        up.step(&mut link, None, &mut card, 60 + LOOK_AGAIN_MS);
        assert_eq!(link.lines, ["1 rec Screen%20Recording%203.rpcap 10"]);
    }
}
