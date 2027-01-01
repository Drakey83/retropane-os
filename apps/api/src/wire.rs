//! What an app answers, as bytes the shell checks (O5 P1,
//! docs/design/app-processes.md): once an app runs behind its own rights,
//! what it hands back is written by code the shell doesn't trust. A Rust
//! enum read straight from such memory with a number it has no case for is
//! undefined, and a jump by it can go anywhere; here every answer is taken
//! a byte at a time, and one that isn't an answer is no answer.
//!
//! Rule 0: Windows CE handed the caller's structures to the server by
//! pointer and trusted their contents; Android and Mach marshal every call
//! both ways. Ours checks only what comes back (the shell's own words going
//! in need none), a few bytes a call, and each enum's list is held whole by
//! the compiler: a new case with no number doesn't build.

use crate::aurora::Style;
use crate::radio::{self, Hidden, WifiAddress, WifiProxy};
use crate::system::{self, Place};
use crate::{Field, MapAsk, NetAsk, Reply, Text};

/// The most bytes an answer takes (a network's name and password, 99).
pub const ROOM: usize = 128;

/// An answer being written, or read back.
pub struct Bytes {
    b: [u8; ROOM],
    n: usize,
    at: usize,
}

impl Bytes {
    /// Nothing written.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            b: [0; ROOM],
            n: 0,
            at: 0,
        }
    }

    fn push(&mut self, b: &[u8]) {
        if let Some(to) = self.b.get_mut(self.n..self.n + b.len()) {
            to.copy_from_slice(b);
            self.n += b.len();
        }
    }

    fn next(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        if end > self.n.min(ROOM) {
            return None;
        }
        let b = self.b.get(self.at..end)?;
        self.at = end;
        Some(b)
    }

    /// `v` written as the whole answer.
    pub fn give<T: Wire>(&mut self, v: &T) {
        (self.n, self.at) = (0, 0);
        v.put(self);
    }

    /// The answer read: `None` when it isn't one, or isn't all of it. Its
    /// bytes are wiped (a password may have been among them).
    pub fn take<T: Wire>(&mut self) -> Option<T> {
        let v = T::take(self);
        let whole = self.at == self.n;
        self.b = [0; ROOM];
        core::hint::black_box(&self.b);
        (self.n, self.at) = (0, 0);
        v.filter(|_| whole)
    }
}

impl Default for Bytes {
    fn default() -> Self {
        Self::new()
    }
}

/// Something an app answers with.
pub trait Wire: Sized {
    /// Written.
    fn put(&self, w: &mut Bytes);
    /// Read back, checked.
    fn take(r: &mut Bytes) -> Option<Self>;
}

impl<const N: usize> Wire for [u8; N] {
    fn put(&self, w: &mut Bytes) {
        w.push(self);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        r.next(N)?.try_into().ok()
    }
}

macro_rules! numbers {
    ($($t:ty),*) => { $(
        impl Wire for $t {
            fn put(&self, w: &mut Bytes) {
                w.push(&self.to_le_bytes());
            }
            fn take(r: &mut Bytes) -> Option<Self> {
                Wire::take(r).map(<$t>::from_le_bytes)
            }
        }
    )* };
}
numbers!(u8, u16, u32, i32);

impl Wire for usize {
    fn put(&self, w: &mut Bytes) {
        (*self as u32).put(w);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        u32::take(r).map(|v| v as usize)
    }
}

impl Wire for bool {
    fn put(&self, w: &mut Bytes) {
        u8::from(*self).put(w);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        match u8::take(r)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, w: &mut Bytes) {
        self.is_some().put(w);
        if let Some(v) = self {
            v.put(w);
        }
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        Some(if bool::take(r)? {
            Some(T::take(r)?)
        } else {
            None
        })
    }
}

impl<const N: usize> Wire for [Text<N>; 3] {
    fn put(&self, w: &mut Bytes) {
        self.iter().for_each(|v| v.put(w));
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        Some([Wire::take(r)?, Wire::take(r)?, Wire::take(r)?])
    }
}

impl<const N: usize> Wire for Text<N> {
    fn put(&self, w: &mut Bytes) {
        let t = self.sane();
        (t.get().len() as u8).put(w);
        w.push(t.get());
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        let n = usize::from(u8::take(r)?);
        if n > N {
            return None;
        }
        r.next(n).map(Self::of)
    }
}

impl<T: Wire> Wire for Hidden<T> {
    fn put(&self, w: &mut Bytes) {
        self.0.put(w);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        T::take(r).map(Self)
    }
}

impl Wire for system::Name {
    fn put(&self, w: &mut Bytes) {
        Text::<24>::of(self.get()).put(w);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        Text::<24>::take(r).map(|t| Self::of(t.get()))
    }
}

/// The settings kept as checked records already (the card's own form).
macro_rules! records {
    ($($t:ty),*) => { $(
        impl Wire for $t {
            fn put(&self, w: &mut Bytes) {
                self.record().put(w);
            }
            fn take(r: &mut Bytes) -> Option<Self> {
                let b: [u8; 4] = Wire::take(r)?;
                Self::of(&b)
            }
        }
    )* };
}
records!(
    system::Buttons,
    system::Power,
    system::RingOrder,
    system::Sounds,
    system::TodayCards
);

macro_rules! fields {
    ($t:ty { $($f:ident),* }) => {
        impl Wire for $t {
            fn put(&self, w: &mut Bytes) {
                $( self.$f.put(w); )*
            }
            fn take(r: &mut Bytes) -> Option<Self> {
                Some(Self { $( $f: Wire::take(r)? ),* })
            }
        }
    };
}
fields!(MapAsk { lat, lon, zoom });
fields!(WifiProxy { host, len, port });
fields!(WifiAddress {
    by_hand,
    addr,
    mask,
    router,
    dns,
    proxy
});

impl Wire for [[u8; 4]; 2] {
    fn put(&self, w: &mut Bytes) {
        w.push(&self[0]);
        w.push(&self[1]);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        Some([Wire::take(r)?, Wire::take(r)?])
    }
}

/// An enum's cases by number.
macro_rules! cases {
    ($t:ty { $( $n:literal $v:ident $(($a:ident))? $({ $($f:ident),* })? ),* $(,)? }) => {
        impl Wire for $t {
            #[cfg_attr(target_os = "none", optimize(size))]
            fn put(&self, w: &mut Bytes) {
                match self {
                    $( Self::$v $(($a))? $({ $($f),* })? => {
                        w.push(&[$n]);
                        $( $a.put(w); )?
                        $( $( $f.put(w); )* )?
                    } )*
                }
            }
            #[cfg_attr(target_os = "none", optimize(size))]
            fn take(r: &mut Bytes) -> Option<Self> {
                Some(match u8::take(r)? {
                    $( $n => {
                        $( let $a = Wire::take(r)?; )?
                        $( $( let $f = Wire::take(r)?; )* )?
                        Self::$v $(($a))? $({ $($f),* })?
                    } )*
                    _ => return None,
                })
            }
        }
    };
}

cases!(Field {
    0 Name, 1 Address, 2 Sentence, 3 Phone, 4 Email, 5 Number, 6 Link, 7 Line, 8 Password,
});
cases!(Reply { 0 Nothing, 1 Redraw, 2 Animate, 3 Close, 4 Open(p), 5 Stop(n), 6 Wait });
cases!(Place {
    0 Home, 1 Weather, 2 App(n), 3 Wallpaper, 4 AppSettings(n), 5 WeatherSettings, 6 Tool(n),
    7 Game(n), 8 Page(n), 9 Ring(n), 10 Sounds, 11 Bluetooth, 12 PageBack(n), 13 NotYet(n),
    14 Lock(n), 15 MusicLibrary, 16 MusicRadio, 17 Film(n), 18 Turn(n), 19 Clock,
    20 WeatherRadar, 21 OldGame(n), 22 Handed(n),
});
cases!(system::Desktop { 0 Modern, 1 Classic });
cases!(system::Motion { 0 Full, 1 Calm, 2 None });
cases!(system::KeySize { 0 Small, 1 Medium, 2 Large });
cases!(system::Light { 0 Auto, 1 Light, 2 Dark });
cases!(system::Wallpaper { 0 BuiltIn, 1 Pack(n), 2 Own });
cases!(system::Color { 0 Wallpaper, 1 Graphite, 2 Hue(h) });
cases!(Style {
    0 Solid, 1 SoftRibbons, 2 Stage, 3 Metal, 4 Weave, 5 FallingLight, 6 Silk, 7 Frost,
    8 Linen, 9 Ripples,
});
cases!(system::Change {
    0 Desktop(v), 1 Motion(v), 2 Light(v), 3 Wallpaper(v), 4 OwnWallpaper(v), 5 Glass(v),
    6 DimAtNight(v), 7 BackdropStyle(v), 8 BackdropPerApp(v), 9 BackdropColor(v),
    10 BackdropLightness(v), 11 LightLevel(v), 12 Tint(v), 13 Streaks(v), 14 Contrast(v),
    15 Original(v), 16 Today(v), 17 Volume(v), 18 Mute(v), 19 Sounds(v), 20 Power(v),
    21 Buttons(v), 22 SlideLists(v), 23 StartHidden(v), 24 ClockSet(v),
    25 Keys(v), 26 Ring(v), 27 Alphabets(v),
});
cases!(radio::Ask {
    0 Power(v), 1 Search, 2 Pair { id, pin, len }, 3 Stop, 4 Connect(v), 5 Disconnect(v),
    6 Forget(v), 7 TestSound, 8 Random, 9 WifiPower(v), 10 WifiScan, 11 WifiLeave,
    12 WifiSave { name, len, pass, plen, hidden }, 13 WifiForget { name, len }, 14 WifiJoin,
    15 WifiInfo, 16 WifiRenew, 17 WifiPing(v), 18 WifiCheck,
    19 WifiAddress { name, len, set }, 20 WifiAddressOf { name, len }, 21 FileAnswer(v),
    22 Rename { id, name, len }, 23 WifiDoze(v), 24 Services { id, off },
});
cases!(radio::Doze { 0 Auto, 1 On, 2 Off });

/// Every question an app can put to the card or the network
/// ([`NetAsk::what`]): one that isn't here is never asked. A new one is
/// added here, or no app gets an answer to it.
pub const QUESTIONS: [&[u8]; 51] = [
    b"ADDR",
    b"RATES",
    b"ICAL",
    b"ICALS",
    b"COVER",
    b"FILES",
    b"FILE",
    b"PUT",
    b"CARDFILES",
    b"CARDFILE",
    b"CARDPUT",
    b"CARDPACK",
    b"CARDSPACE",
    b"CARDLIB",
    b"CARDSONG",
    b"CARDCOVER",
    b"CARDQUEUE",
    b"CARDKEEP",
    b"CARDPICK",
    b"CARDPLAY",
    b"CARDRADIO",
    b"CARDPLS",
    b"CARDPLSSAVE",
    b"CARDPLSDROP",
    b"CARDDEL",
    b"CARDLIST",
    b"CARDHUB",
    b"HUB",
    b"CARDPORTS",
    b"CARDPORTDEL",
    // R1062: a song's synced lyrics (its `.lrc` beside it)
    b"CARDLYRICS",
    // R1067: a cover's finished picture from the card's kept ones (else
    // its key, or two), and one kept there by it
    b"CARDART",
    b"CARDARTPUT",
    // R1111: the film's keys and its state; the films on the cards, one's
    // small picture; the full screen's bar
    b"CARDFILM",
    b"CARDFILMS",
    b"CARDFILMPIC",
    b"CARDFILMBAR",
    b"CARDAREA",
    // R682: a piece of a game's picture
    b"CARDGAMEPIC",
    b"CARDGAMESCENE",
    // ... the programs on both cards, and one's own icon
    b"CARDGAMES",
    b"CARDGAMESON",
    b"CARDGAMEICON",
    // R940: how the records stand with LegacySync's PC ("go": now)
    b"CARDSYNC",
    // R1236: the games among the programs on the cards
    b"CARDGAMESNEW",
    // R1146: the map and rain of the desktop's Radar widget
    b"CARDRADAR",
    // ... and the station its Radio widget plays, by its place in the store
    b"CARDSTATION",
    // ... and that station's logo
    b"CARDLOGO",
    // R1352: File Explorer's folders, its program alone (ADR-0045)
    b"CARDDIR",
    crate::door::EDIT,
    // R1452: a step of an old program's install, the Installer alone
    crate::install::ASK,
];

/// [`QUESTIONS`] in one number, their order in it: a question goes by its
/// place, so a program whose list is another's asks for something else than it
/// means (a build's Games page with an older card file had no games,
/// 2026-12-29). The shell refuses such a one (`Opening::layout`).
pub const LANGUAGE: u32 = {
    let (mut h, mut k) = (0x811C_9DC5u32, 0);
    while k < QUESTIONS.len() {
        let mut i = 0;
        while i < QUESTIONS[k].len() {
            h = (h ^ QUESTIONS[k][i] as u32).wrapping_mul(0x0100_0193);
            i += 1;
        }
        h = (h ^ 0xFF).wrapping_mul(0x0100_0193);
        k += 1;
    }
    h
};

impl Wire for NetAsk {
    fn put(&self, w: &mut Bytes) {
        let k = QUESTIONS.iter().position(|q| *q == self.what);
        debug_assert!(k.is_some(), "a question not in QUESTIONS: {:?}", self.what);
        (k.unwrap_or(QUESTIONS.len()) as u8).put(w);
        self.arg.put(w);
    }
    fn take(r: &mut Bytes) -> Option<Self> {
        let what = *QUESTIONS.get(usize::from(u8::take(r)?))?;
        Some(Self {
            what,
            arg: Wire::take(r)?,
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// `v` comes back as itself, and no shorter or longer run of its bytes
    /// is taken for an answer.
    fn same<T: Wire + PartialEq + core::fmt::Debug>(v: T) {
        let mut b = Bytes::new();
        b.give(&v);
        let (kept, n) = (b.b, b.n);
        assert!(n <= ROOM);
        assert_eq!(b.take::<T>().as_ref(), Some(&v));
        assert_eq!(b.b, [0; ROOM], "its bytes wiped");
        for cut in 0..n {
            let mut b = Bytes {
                b: kept,
                n: cut,
                at: 0,
            };
            assert_eq!(b.take::<T>(), None, "{v:?} cut at {cut}");
        }
        if n < ROOM {
            let mut b = Bytes {
                b: kept,
                n: n + 1,
                at: 0,
            };
            assert_eq!(b.take::<T>(), None, "{v:?} and a byte more");
        }
    }

    #[test]
    fn every_kind_of_answer_comes_back_as_itself() {
        use system::{Change, Color, Desktop, Light, Motion, Wallpaper};
        same(None::<u32>);
        same(Some(0xFF12_3456u32));
        same(Some(true));
        same(Some(Field::Password));
        for r in [
            Reply::Nothing,
            Reply::Redraw,
            Reply::Animate,
            Reply::Wait,
            Reply::Close,
            Reply::Open(Place::Home),
            Reply::Open(Place::App(7)),
            Reply::Open(Place::NotYet(system::Name::of(b"Snake"))),
            Reply::Open(Place::Lock(2)),
            Reply::Open(Place::OldGame(0x89AB_CDEF)),
            Reply::Stop(3),
            Reply::Stop(crate::desktop::STOP_ALL),
        ] {
            same(r);
        }
        for c in [
            Change::Desktop(Desktop::Classic),
            Change::Motion(Motion::Calm),
            Change::Light(Light::Dark),
            Change::Wallpaper(Wallpaper::Pack(9)),
            Change::OwnWallpaper(300),
            Change::DimAtNight(true),
            Change::BackdropColor(Color::Hue(105)),
            Change::Today(system::TodayCards::DEFAULT),
            Change::Ring(system::RingOrder::DEFAULT),
            Change::Sounds(system::Sounds::DEFAULT),
            Change::Power(system::Power::DEFAULT),
            Change::Buttons(system::Buttons::DEFAULT),
            Change::SlideLists(true),
            Change::StartHidden(0x0105),
            Change::Keys(system::KeySize::Large),
            Change::Alphabets(3),
            Change::ClockSet(29_000_000),
        ] {
            same(Some(c));
        }
        for s in Style::ALL {
            same(Some(Change::BackdropStyle(s)));
        }
        same(Some(radio::Ask::WifiSave {
            name: [b'n'; 32],
            len: 32,
            pass: Hidden([b'p'; radio::PASS]),
            plen: 63,
            hidden: true,
        }));
        same(Some(radio::Ask::Services { id: 0x81, off: 1 }));
        same(Some(radio::Ask::Rename {
            id: 0x81,
            name: [b'n'; 32],
            len: 32,
        }));
        for d in [
            None,
            Some(radio::Doze::Auto),
            Some(radio::Doze::On),
            Some(radio::Doze::Off),
        ] {
            same(Some(radio::Ask::WifiDoze(d)));
        }
        same(Some(radio::Ask::Pair {
            id: 3,
            pin: Hidden([b'1'; radio::PIN]),
            len: 4,
        }));
        same(Some(radio::Ask::WifiAddress {
            name: [b'n'; 32],
            len: 5,
            set: WifiAddress {
                by_hand: true,
                addr: [10, 0, 0, 2],
                mask: [255, 255, 255, 0],
                router: [10, 0, 0, 1],
                dns: [[1, 1, 1, 1], [8, 8, 8, 8]],
                proxy: {
                    let mut p = WifiProxy {
                        len: 63,
                        port: 65_535,
                        ..WifiProxy::default()
                    };
                    p.host.fill(b'p');
                    p
                },
            },
        }));
        same(Some(MapAsk {
            lat: -33_868_820,
            lon: 151_209_290,
            zoom: 10,
        }));
    }

    #[test]
    fn a_question_is_taken_by_its_own_name_only() {
        for q in QUESTIONS {
            let mut b = Bytes::new();
            b.give(&Some(NetAsk {
                what: q,
                arg: Text::of(b"1 pic 0"),
            }));
            let a = b.take::<Option<NetAsk>>().flatten().expect("a question");
            assert_eq!((a.what, a.arg.get()), (q, &b"1 pic 0"[..]));
        }
        let mut b = Bytes::new();
        b.push(&[1, QUESTIONS.len() as u8, 0]);
        assert!(b.take::<Option<NetAsk>>().is_none());
    }

    /// Any bytes at all: an answer or none, never a panic, and an answer
    /// taken is one that can be given again.
    #[test]
    fn bytes_that_are_no_answer_are_refused() {
        let mut r = 0x9E37_79B9u32;
        let mut next = || {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            r
        };
        let mut taken = 0;
        for _ in 0..200_000 {
            let mut b = Bytes::new();
            // (small numbers often: a case's number is one)
            b.b.iter_mut().for_each(|v| {
                let x = next();
                *v = if x & 0x300 == 0 {
                    x as u8
                } else {
                    (x & 7) as u8
                };
            });
            b.n = (next() % (ROOM as u32 + 40)) as usize;
            let again = |b: &Bytes| Bytes {
                b: b.b,
                n: b.n,
                at: 0,
            };
            if let Some(v) = again(&b).take::<Reply>() {
                same(v);
                taken += 1;
            }
            if let Some(v) = again(&b).take::<Option<system::Change>>() {
                same(v);
            }
            if let Some(v) = again(&b).take::<Option<radio::Ask>>() {
                same(v);
            }
            let _ = again(&b).take::<Option<NetAsk>>();
            let _ = again(&b).take::<[Text<24>; 3]>();
        }
        assert!(taken > 100);
    }

    /// Every question written in an app's source is one the shell takes.
    #[test]
    fn no_app_asks_what_the_shell_refuses() {
        let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        let mut dirs = std::vec![apps];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).expect("apps").flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    files.push(p);
                }
            }
        }
        let mut seen = 0;
        for f in files {
            let text = std::fs::read_to_string(&f).expect("a source");
            for mark in ["what: b\"", "card_q(b\"", "b\"CARD"] {
                for (i, _) in text.match_indices(mark) {
                    let from = i + mark.find("b\"").unwrap() + 2;
                    let word = text[from..].split('"').next().unwrap().as_bytes();
                    // (a label or a test's own word isn't a question)
                    if word == b"CARD" || word.iter().any(|c| !c.is_ascii_uppercase()) {
                        continue;
                    }
                    assert!(
                        QUESTIONS.contains(&word),
                        "{}: {:?}",
                        f.display(),
                        core::str::from_utf8(word)
                    );
                    seen += 1;
                }
            }
        }
        assert!(seen > 30);
    }
}
