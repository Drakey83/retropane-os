//! A song's synced lyrics found online (finding 47): the one record LRCLIB
//! (lrclib.net: free, open, no key) has for its artist, title and length,
//! asked for as the song starts, read a bite a pass, and kept on the card
//! as a plain `.lrc` with the OS's own files, a miss too
//! ([`rp_player::cardfiles::lyrics_keep`]). The user's own file beside the
//! song always comes first: this is asked only when there is none.
//!
//! Rule 0. Players on a phone ask a server of their own at every play, or
//! search and pick from a list of versions; LRCLIB's search answers with
//! 235 KB for a known song. Ours asks for the one version by its length, so
//! the words can't run ahead of the song, reads only up to the words' end
//! (4.8 KB of a 34 KB record), and asks once a song: played again, it is a
//! read off the card. The words are unpacked as they come, never the record
//! held.

use rp_hal_api::BlockDevice;
use rp_player::cardfiles::{LYRICS_MAX, lyrics_keep, lyrics_key};

use crate::streetload::{Came, Net};

/// The longest address asked for (the stream reader's own is 512).
const URL: usize = 480;
/// Read a pass at most.
const BITE: usize = 2048;
/// An answer awaited before it is given up, and the connection waited for
/// while another has it (ms).
const PATIENCE: u64 = 25_000;
const BUSY: u64 = 60_000;
/// Between two asks for a connection another has.
const REST: u64 = 2_000;
/// The record's length may differ from the song's this much (seconds):
/// LRCLIB's own rule is 2, and the two may round apart.
const APART: u32 = 3;

/// How a song's lyrics stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stands {
    /// Not asked for, or found and kept: the card says.
    Card,
    /// On their way.
    Looking,
    /// Found, and the card did not take them ([`Loader::held`]).
    Held,
    /// Nobody has them.
    Nobody,
    /// The network was away, or the answer was lost.
    Away,
}

/// What a pass did, for the log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Did {
    /// Nothing to say.
    Nothing,
    /// Asked for.
    Asked,
    /// In: their bytes, after so many ms, and why the card has them not.
    Came(usize, u64, Result<(), &'static str>),
    /// Nobody has them (kept too, or why not).
    Nobody(Result<(), &'static str>),
    /// No answer.
    Away,
}

/// What a pass works with.
pub struct With<'a, D, N> {
    /// The card and where its volume starts.
    pub card: Option<(&'a mut D, u32)>,
    /// The network.
    pub net: &'a mut N,
    /// The words' room, [`LYRICS_MAX`] bytes, the same while it looks.
    pub room: &'a mut [u8],
    /// What the card's free space is looked for with.
    pub scratch: &'a mut [u8],
    /// The stylus is down or something moves: nothing is written.
    pub busy: bool,
    /// The day's number.
    pub today: u32,
    /// Milliseconds.
    pub now: u64,
}

/// A record read as it comes: its length and its synced words.
struct Record {
    /// How much of each name has just been seen.
    names: [u8; 2],
    /// What the bytes are now.
    at: At,
    secs: Option<u32>,
    /// The words written into the room so far.
    got: usize,
    /// Longer than the room: cut at a line.
    cut: bool,
    /// A UTF-16 half waiting for its other.
    half: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    /// Between, looking for a name.
    Any,
    /// The length's digits.
    Secs,
    /// The words' value begins: a string or `null`.
    Begin,
    Words,
    /// After a backslash.
    Escape,
    /// `\u`'s digits left, and what they made.
    Unit(u8, u32),
    /// The words' end was read.
    Over,
}

/// Names as they stand in the record. One inside a string has its quotes
/// escaped there (`\"`), so it never matches.
const NAMES: [&[u8]; 2] = [b"\"duration\":", b"\"syncedLyrics\":"];

impl Record {
    const START: Self = Self {
        names: [0; 2],
        at: At::Any,
        secs: None,
        got: 0,
        cut: false,
        half: 0,
    };

    fn put(&mut self, c: u32, room: &mut [u8]) {
        let c = char::from_u32(c).unwrap_or('?');
        if (c < ' ' && c != '\n') || self.cut {
            return;
        }
        let mut b = [0; 4];
        let b = c.encode_utf8(&mut b).as_bytes();
        match room.get_mut(self.got..self.got + b.len()) {
            Some(o) => {
                o.copy_from_slice(b);
                self.got += b.len();
            }
            None => self.cut = true,
        }
    }

    /// A byte of the words as it is (UTF-8 goes through a byte at a time).
    fn byte(&mut self, b: u8, room: &mut [u8]) {
        if self.cut || b < b' ' {
            return;
        }
        match room.get_mut(self.got) {
            Some(o) => {
                *o = b;
                self.got += 1;
            }
            None => self.cut = true,
        }
    }

    fn feed(&mut self, bytes: &[u8], room: &mut [u8]) {
        for &b in bytes {
            self.at = match self.at {
                At::Over => return,
                At::Any => {
                    let mut at = At::Any;
                    for (k, name) in NAMES.iter().enumerate() {
                        let n = usize::from(self.names[k]);
                        self.names[k] = if name[n] == b {
                            n as u8 + 1
                        } else {
                            u8::from(name[0] == b)
                        };
                        if usize::from(self.names[k]) == name.len() {
                            self.names = [0; 2];
                            at = [At::Secs, At::Begin][k];
                            break;
                        }
                    }
                    at
                }
                At::Secs if b.is_ascii_digit() => {
                    let s = self.secs.unwrap_or(0);
                    self.secs = Some(s.saturating_mul(10).saturating_add(u32::from(b - b'0')));
                    At::Secs
                }
                At::Secs if b == b' ' => At::Secs,
                At::Secs => At::Any,
                At::Begin if b == b' ' => At::Begin,
                At::Begin if b == b'"' => At::Words,
                // (`null`: it has none that are timed)
                At::Begin => At::Over,
                At::Words => match b {
                    b'"' => At::Over,
                    b'\\' => At::Escape,
                    _ => {
                        self.byte(b, room);
                        At::Words
                    }
                },
                At::Escape => match b {
                    b'u' => At::Unit(4, 0),
                    _ => {
                        let c = match b {
                            b'n' => b'\n',
                            b't' => b' ',
                            b'r' | b'b' | b'f' => 0,
                            c => c,
                        };
                        self.put(u32::from(c), room);
                        At::Words
                    }
                },
                At::Unit(left, was) => {
                    let u = was << 4 | char::from(b).to_digit(16).unwrap_or(0);
                    if left > 1 {
                        At::Unit(left - 1, u)
                    } else {
                        match u {
                            0xD800..0xDC00 => self.half = u,
                            0xDC00..0xE000 => {
                                let c = 0x1_0000 + ((self.half & 0x3FF) << 10) + (u & 0x3FF);
                                self.put(c, room);
                            }
                            u => self.put(u, room),
                        }
                        At::Words
                    }
                }
            };
        }
    }

    /// The words' length, whole lines alone.
    fn words(&self, room: &[u8]) -> usize {
        let w = &room[..self.got.min(room.len())];
        if self.cut {
            w.iter().rposition(|&c| c == b'\n').map_or(0, |e| e + 1)
        } else {
            w.len()
        }
    }
}

/// The song looked for and how it goes.
pub struct Loader {
    key: u32,
    secs: u32,
    stands: Stands,
    url: [u8; URL],
    url_n: usize,
    /// Asked for (the first time, for the wait on the connection) at.
    since: Option<u64>,
    asked: bool,
    rest: u64,
    record: Record,
    /// The answer is in and is to be written: whether anybody had it.
    owed: Option<bool>,
    /// The words' sum as they came in: the room is lent, and another may
    /// have it before they are written.
    sum: u32,
}

/// The words' sum.
fn sum(w: &[u8]) -> u32 {
    w.iter().fold(0x811C_9DC5, |h: u32, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

impl Loader {
    /// Nothing asked for.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            key: 0,
            secs: 0,
            stands: Stands::Card,
            url: [0; URL],
            url_n: 0,
            since: None,
            asked: false,
            rest: 0,
            record: Record::START,
            owed: None,
            sum: 0,
        }
    }

    /// Whether a pass has nothing to do.
    #[must_use]
    pub fn idle(&self) -> bool {
        self.stands != Stands::Looking
    }

    /// Whether they are coming (the Wi-Fi radio kept awake for them).
    #[must_use]
    pub const fn fetching(&self) -> bool {
        self.asked
    }

    /// How the song of `key` stands.
    #[must_use]
    pub fn stands(&self, key: u32) -> Stands {
        if key == self.key {
            self.stands
        } else {
            Stands::Card
        }
    }

    /// The song by `artist` called `title`, `secs` long, looked for, in
    /// place of any other.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn ask(&mut self, artist: &[u8], title: &[u8], secs: u32) {
        let key = lyrics_key(artist, title, secs);
        let mut n = 0;
        let mut put = |b: &[u8]| {
            let room = self.url.get_mut(n..n + b.len());
            n += b.len();
            room.map(|o| o.copy_from_slice(b)).is_some()
        };
        let mut whole = true;
        for (name, words) in [
            (&b"https://lrclib.net/api/get?artist_name="[..], artist),
            (b"&track_name=", title),
        ] {
            whole &= put(name);
            for &b in words.trim_ascii() {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                whole &= if b.is_ascii_alphanumeric() {
                    put(&[b])
                } else {
                    put(&[b'%', HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]])
                };
            }
        }
        whole &= put(b"&duration=");
        for ten in [10_000, 1_000, 100, 10, 1] {
            if secs >= ten || ten == 1 {
                whole &= put(&[b'0' + (secs / ten % 10) as u8]);
            }
        }
        (self.key, self.secs, self.url_n) = (key, secs, n);
        (self.since, self.rest, self.owed) = (None, 0, None);
        self.stands = if whole {
            Stands::Looking
        } else {
            Stands::Nobody
        };
        // (one on its way for another song is let go at the next pass)
    }

    /// One step.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn pass<D: BlockDevice, N: Net>(&mut self, w: &mut With<'_, D, N>) -> Did {
        if self.stands != Stands::Looking {
            return Did::Nothing;
        }
        if let Some(found) = self.owed {
            return if w.busy {
                Did::Nothing
            } else {
                self.keep(found, w)
            };
        }
        let Some(since) = self.since else {
            // (another song's answer still coming)
            if core::mem::take(&mut self.asked) {
                w.net.done();
            }
            (self.since, self.rest) = (Some(w.now), 0);
            return Did::Nothing;
        };
        if !self.asked {
            if !w.net.online() || w.now.saturating_sub(since) > BUSY {
                return self.away();
            }
            if w.now < self.rest {
                return Did::Nothing;
            }
            if !w.net.ask(&self.url[..self.url_n]) {
                self.rest = w.now + REST;
                return Did::Nothing;
            }
            (self.asked, self.since, self.record) = (true, Some(w.now), Record::START);
            return Did::Asked;
        }
        let mut bite = [0u8; BITE];
        let room = w.room.len().min(LYRICS_MAX);
        let ended = match w.net.read(&mut bite) {
            Came::Bytes(n) => {
                self.record.feed(&bite[..n.min(BITE)], &mut w.room[..room]);
                self.record.at == At::Over
            }
            Came::Wait => {
                if w.now.saturating_sub(since) < PATIENCE {
                    return Did::Nothing;
                }
                true
            }
            Came::End => true,
        };
        if !ended {
            return Did::Nothing;
        }
        let refused = w.net.refused();
        w.net.done();
        self.asked = false;
        if self.record.at == At::Over {
            // (another version's words would run away from the song)
            let ours = |s: u32| s.abs_diff(self.secs) <= APART;
            let words = self.record.words(&w.room[..room]);
            self.sum = sum(&w.room[..words]);
            self.owed = Some(words > 0 && self.record.secs.is_none_or(ours));
        } else if refused == Some(404) {
            self.owed = Some(false);
        } else {
            return self.away();
        }
        Did::Nothing
    }

    /// A lost answer told: the next ask looks again.
    pub fn let_go(&mut self) {
        if self.stands == Stands::Away {
            self.stands = Stands::Card;
        }
    }

    const fn away(&mut self) -> Did {
        self.stands = Stands::Away;
        Did::Away
    }

    /// Words the card did not take ([`Stands::Held`]), out of the `room`
    /// they came into: their length in `out`. `None` once another answer has
    /// been in it (they are then to be asked for again).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn held(&mut self, room: &[u8], out: &mut [u8]) -> Option<usize> {
        let words = room.get(..self.record.words(room))?;
        if self.stands == Stands::Held
            && sum(words) == self.sum
            && let Some(o) = out.get_mut(..words.len())
        {
            o.copy_from_slice(words);
            return Some(words.len());
        }
        self.stands = Stands::Card;
        None
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn keep<D: BlockDevice, N>(&mut self, found: bool, w: &mut With<'_, D, N>) -> Did {
        self.owed = None;
        let n = self.record.words(w.room);
        if found && sum(&w.room[..n]) != self.sum {
            return self.away();
        }
        let words = found.then(|| &w.room[..n]);
        let kept = w.card.as_mut().map_or(Err("no card"), |(d, start)| {
            lyrics_keep(&mut **d, *start, self.key, words, w.today, w.scratch)
        });
        if found {
            self.stands = if kept.is_ok() {
                Stands::Card
            } else {
                Stands::Held
            };
            Did::Came(n, w.now.saturating_sub(self.since.unwrap_or(w.now)), kept)
        } else {
            self.stands = Stands::Nobody;
            Did::Nobody(kept)
        }
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::{Card, card, exfat_card};
    use rp_player::cardfiles::{Kept, lyrics_kept};

    /// A made record, its words nobody's.
    const FOUND: &str = r#"{"id":7,"name":"A \"syncedLyrics\": song","trackName":"A Song","artistName":"Low Band","albumName":"One","duration":257.0,"instrumental":false,"plainLyrics":"one\ntwo","syncedLyrics":"[00:01.50] first \"line\"\n[00:04.00] caf\u00e9 \ud83c\udfb5\n[00:09.00] back\\slash","lyricsfile":"syncedLyrics"}"#;
    const WORDS: &str = "[00:01.50] first \"line\"\n[00:04.00] café 🎵\n[00:09.00] back\\slash";

    struct Server {
        up: bool,
        taken: bool,
        silent: bool,
        body: String,
        status: Option<u16>,
        piece: usize,
        at: Option<usize>,
        asked: Vec<String>,
    }

    impl Server {
        fn of(body: &str) -> Self {
            Self {
                up: true,
                taken: false,
                silent: false,
                body: body.into(),
                status: None,
                piece: 1400,
                at: None,
                asked: Vec::new(),
            }
        }
    }

    impl Net for Server {
        fn online(&self) -> bool {
            self.up
        }
        fn ask(&mut self, url: &[u8]) -> bool {
            assert!(self.at.is_none(), "one answer at a time");
            if self.taken {
                return false;
            }
            self.asked.push(String::from_utf8(url.to_vec()).unwrap());
            self.at = Some(0);
            true
        }
        fn read(&mut self, out: &mut [u8]) -> Came {
            let at = self.at.expect("asked");
            if self.silent {
                return Came::Wait;
            }
            let b = self.body.as_bytes();
            let n = out.len().min(self.piece).min(b.len() - at);
            if n == 0 || self.status.is_some() {
                return Came::End;
            }
            out[..n].copy_from_slice(&b[at..at + n]);
            self.at = Some(at + n);
            Came::Bytes(n)
        }
        fn done(&mut self) {
            self.at = None;
        }
        fn refused(&self) -> Option<u16> {
            self.status
        }
    }

    fn run(l: &mut Loader, (c, start): (&mut Card, u32), n: &mut Server, from: u64) -> Vec<Did> {
        let (mut scratch, mut room) = (vec![0; 32 * 1024], vec![0; LYRICS_MAX]);
        let mut said = Vec::new();
        for k in 0..400u64 {
            let d = l.pass(&mut With {
                card: Some((&mut *c, start)),
                net: &mut *n,
                room: &mut room,
                scratch: &mut scratch,
                busy: k % 3 == 0,
                today: 9_000,
                now: from + k * 200,
            });
            if d != Did::Nothing {
                said.push(d);
            }
        }
        said
    }

    fn on_card(c: &mut Card, start: u32, key: u32) -> (Kept, String) {
        let mut out = vec![0; LYRICS_MAX];
        let k = lyrics_kept(c, start, key, 9_001, &mut out);
        let n = if let Kept::Words(n) = k { n } else { 0 };
        (k, String::from_utf8(out[..n].to_vec()).unwrap())
    }

    #[test]
    fn a_song_s_words_are_found_by_its_length_and_kept_on_the_card() {
        for (mut c, start) in [card(), exfat_card()] {
            // (whatever the pieces it comes in)
            for piece in [1, 7, 1400] {
                let (mut l, mut n) = (Loader::new(), Server::of(FOUND));
                n.piece = piece;
                l.ask(b"Low Band", b"A Song & more", 256);
                let key = lyrics_key(b"Low Band", b"A Song & more", 256);
                assert_eq!(l.stands(key), Stands::Looking);
                let said = run(&mut l, (&mut c, start), &mut n, 0);
                assert!(
                    matches!(said[..], [Did::Asked, Did::Came(b, _, Ok(()))] if b == WORDS.len())
                        || piece == 1,
                    "{said:?}"
                );
                if piece > 1 {
                    assert_eq!(l.stands(key), Stands::Card);
                    assert_eq!(
                        on_card(&mut c, start, key),
                        (Kept::Words(WORDS.len()), WORDS.to_string())
                    );
                }
                assert_eq!(
                    n.asked,
                    [
                        "https://lrclib.net/api/get?artist_name=Low%20Band&track_name=A%20Song%20%26%20more&duration=256"
                    ]
                );
            }
        }
    }

    /// A full card: the words are shown from the room they came into, and
    /// why they were not kept is said; once the room was another's they are
    /// asked for again, never shown wrong.
    #[test]
    fn words_a_full_card_did_not_take_are_shown_all_the_same() {
        let (mut c, start) = card();
        let mut scratch = vec![0; 32 * 1024];
        {
            let mut v = rp_fat::AnyVolume::mount(&mut c, start).unwrap();
            let mut n = 0;
            for size in [1 << 20, 64 << 10, 4 << 10, 512] {
                while v.reserve(&format!("F{n}.BIN"), size, &mut scratch).is_ok() {
                    n += 1;
                }
            }
        }
        let (mut l, mut n) = (Loader::new(), Server::of(FOUND));
        l.ask(b"Low Band", b"A Song", 257);
        let key = lyrics_key(b"Low Band", b"A Song", 257);
        let mut room = vec![0; LYRICS_MAX];
        let mut said = Vec::new();
        for k in 0..20 {
            said.push(l.pass(&mut With {
                card: Some((&mut c, start)),
                net: &mut n,
                room: &mut room,
                scratch: &mut scratch,
                busy: false,
                today: 9_000,
                now: k * 200,
            }));
        }
        said.retain(|d| *d != Did::Nothing);
        assert!(
            matches!(
                said[..],
                [Did::Asked, Did::Came(_, _, Err("the card is full"))]
            ),
            "{said:?}"
        );
        assert_eq!(l.stands(key), Stands::Held);
        let mut out = vec![0; LYRICS_MAX];
        for _ in 0..2 {
            let n = l.held(&room, &mut out).expect("still in the room");
            assert_eq!(&out[..n], WORDS.as_bytes());
        }
        room[3] ^= 1;
        assert_eq!(l.held(&room, &mut out), None);
        assert_eq!(l.stands(key), Stands::Card, "asked for again");
    }

    #[test]
    fn a_miss_is_kept_and_a_lost_answer_is_not() {
        let (mut c, start) = card();
        let key = lyrics_key(b"Low Band", b"A Song", 257);
        let mut look = |n: &mut Server, from| {
            let mut l = Loader::new();
            l.ask(b"Low Band", b"A Song", 257);
            let said = run(&mut l, (&mut c, start), n, from);
            (said, l.stands(key), on_card(&mut c, start, key).0)
        };
        // away, the connection another's, silent, cut short
        let mut n = Server::of(FOUND);
        n.up = false;
        assert_eq!(
            look(&mut n, 0),
            (vec![Did::Away], Stands::Away, Kept::Unknown)
        );
        let mut n = Server::of(FOUND);
        n.taken = true;
        assert_eq!(
            look(&mut n, 0),
            (vec![Did::Away], Stands::Away, Kept::Unknown)
        );
        let mut n = Server::of(FOUND);
        n.silent = true;
        let lost = (vec![Did::Asked, Did::Away], Stands::Away, Kept::Unknown);
        assert_eq!(look(&mut n, 0), lost);
        assert_eq!(look(&mut Server::of(&FOUND[..260]), 0), lost);
        let mut n = Server::of("");
        n.status = Some(503);
        assert_eq!(look(&mut n, 0), lost);
        // nobody has it; another version's; not timed
        let miss = (
            vec![Did::Asked, Did::Nobody(Ok(()))],
            Stands::Nobody,
            Kept::Nobody,
        );
        let mut n = Server::of("");
        n.status = Some(404);
        assert_eq!(look(&mut n, 0), miss);
        assert_eq!(
            look(&mut Server::of(&FOUND.replace("257.0", "301.0")), 0),
            miss
        );
        let untimed =
            r#"{"duration":257.0,"plainLyrics":"x","syncedLyrics":null,"lyricsfile":null}"#;
        assert_eq!(look(&mut Server::of(untimed), 0), miss);
    }

    /// The service's own answer, saved from it to the file `RP_LRC`
    /// (never in the repository: the words are somebody's), for the song of
    /// `RP_LRC_SECS`: read whole and kept.
    #[test]
    #[ignore = "wants an answer saved from the service"]
    fn an_answer_saved_from_the_service_is_read() {
        let body = std::fs::read_to_string(std::env::var("RP_LRC").unwrap()).unwrap();
        let secs = std::env::var("RP_LRC_SECS").unwrap().parse().unwrap();
        let (mut c, start) = card();
        let (mut l, mut n) = (Loader::new(), Server::of(&body));
        l.ask(b"a", b"b", secs);
        let said = run(&mut l, (&mut c, start), &mut n, 0);
        let (kept, words) = on_card(&mut c, start, lyrics_key(b"a", b"b", secs));
        std::println!("{said:?} {kept:?}, {} lines", words.lines().count());
        assert!(matches!(kept, Kept::Words(_)) && words.starts_with('['));
    }

    #[test]
    fn a_long_record_is_cut_at_a_line_and_a_new_song_takes_its_place() {
        let (mut c, start) = card();
        let long: String = (0..900).map(|k| format!("[05:00.00]{k:020}\\n")).collect();
        let body = format!(r#"{{"duration":300.0,"syncedLyrics":"{long}"}}"#);
        let (mut l, mut n) = (Loader::new(), Server::of(&body));
        l.ask(b"a", b"b", 300);
        run(&mut l, (&mut c, start), &mut n, 0);
        let (_, words) = on_card(&mut c, start, lyrics_key(b"a", b"b", 300));
        assert!(words.len() > LYRICS_MAX - 40 && words.ends_with('\n'));
        // Another song in the middle of it: the first is let go.
        n.piece = 4;
        l.ask(b"a", b"c", 300);
        let mut room = vec![0; LYRICS_MAX];
        for k in 0..40 {
            l.pass(&mut With {
                card: None::<(&mut Card, u32)>,
                net: &mut n,
                room: &mut room,
                scratch: &mut [],
                busy: false,
                today: 1,
                now: k,
            });
        }
        assert!(l.fetching());
        let mut m = Server::of(FOUND);
        m.at = Some(0);
        l.ask(b"Low Band", b"A Song", 257);
        let said = run(&mut l, (&mut c, start), &mut m, 100);
        assert!(matches!(said[..], [Did::Asked, Did::Came(..)]), "{said:?}");
        assert_eq!(l.stands(lyrics_key(b"a", b"c", 300)), Stands::Card);
    }
}
