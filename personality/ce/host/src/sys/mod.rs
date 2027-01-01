//! The system libraries behind the one door (`rp_hal_ce::way`): windows,
//! drawing, sound and the arithmetic an old compiler calls by name, all in
//! safe code. A function is given a [`Cx`]: its arguments, and the
//! [`Machine`] they mean something on. On the X51v that is the program's
//! own process; in the tests it is a block of bytes and a script.
//!
//! The behaviours are Microsoft's public documentation of each function.

pub mod answers;
pub mod ask;
pub mod clock;
pub mod crt;
pub mod desk;
pub mod dialog;
pub mod draw;
pub mod few;
mod fps;
pub mod gdi;
pub mod gles;
pub mod gx;
pub mod images;
mod letter_art;
pub mod letters;
mod lists;
pub mod menu;
pub mod more;
pub mod net;
mod pictures;
pub mod play;
pub mod reg;
pub mod res;
pub mod scan;
pub mod tape;
pub mod user;
pub mod wave;

use alloc::vec::Vec;

use rp_ce_api::{Dll, Entry, Key, Library};

use self::desk::{Input, Screen};
use self::wave::Heard;
use crate::windows::Rect;

/// `coredll`'s functions that lie beside these (`rp_hal_ce::COREDLL`) and are
/// called from here, in [`SYSTEM`]'s order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "each is SYSTEM's name")]
pub enum Sys {
    Fgetc,
    Fseek,
    Ftell,
    Malloc,
    Free,
    Realloc,
    Move,
    Set,
    Compare,
    CompareAnyCase,
    LowerAll,
    UpperAll,
    Lower,
    Upper,
    Clock,
    OwnPath,
    OpenFile,
    ReadFile,
    WriteFile,
    CloseFile,
    Event,
    LocalTime,
    FlushCode,
    WaitMany,
    FindFirst,
    FindClose,
}

/// Their names.
pub const SYSTEM: [&str; 26] = [
    "fgetc",
    "fseek",
    "ftell",
    "malloc",
    "free",
    "realloc",
    "memmove",
    "memset",
    "wcscmp",
    "_wcsicmp",
    "_wcslwr",
    "_wcsupr",
    "towlower",
    "towupper",
    "GetTickCount",
    "GetModuleFileNameW",
    "_wfopen",
    "fread",
    "fwrite",
    "fclose",
    "EventModify",
    "GetLocalTime",
    "FlushInstructionCache",
    "WaitForMultipleObjects",
    "FindFirstFileW",
    "FindClose",
];

/// What a function here may ask of the program and the device. An address is
/// the program's own, or it faults and the program ends (`rp_hal_ce`).
pub trait Machine {
    /// Bytes from the program's memory.
    fn read(&self, at: u32, to: &mut [u8]);
    /// The word there: an argument, which a game's thousand calls a frame
    /// each have a few of.
    fn word(&self, at: u32) -> u32 {
        let mut b = [0; 4];
        self.read(at, &mut b);
        u32::from_le_bytes(b)
    }
    /// `f` with bytes of it to read, where they lie if they can be lent
    /// (a recording is told of them, so it has a copy).
    fn lend(&self, at: u32, len: usize, f: &mut dyn FnMut(&[u8])) {
        let mut b = alloc::vec![0; len];
        self.read(at, &mut b);
        f(&b);
    }
    /// Bytes into it.
    fn write(&self, at: u32, from: &[u8]);
    /// `f` with a stretch of it: a picture's, a sound's. `f` asks nothing
    /// of the machine.
    fn bytes(&self, at: u32, len: usize, f: &mut dyn FnMut(&mut [u8]));
    /// One of the program's functions.
    fn call(&self, f: u32, a: [u32; 4]) -> u32;
    /// One of `coredll`'s functions beside these.
    fn system(&self, which: Sys, a: [u32; 4]) -> u32;
    /// `SetLastError`.
    fn error(&self, e: u32);
    /// The program's end.
    fn exit(&self, code: u32) -> !;
    /// `len` bytes from one place of the program's to another, which may
    /// share some.
    fn copy(&self, to: u32, from: u32, len: u32) {
        self.system(Sys::Move, [to, from, len, 0]);
    }
    /// The place of the thread that asks.
    fn thread(&self) -> usize;
    /// What the windows remember, held; other threads wait.
    fn desk(&self) -> desk::Held<'_>;
    /// The place of the thread whose number (`GetCurrentThreadId`) is `n`.
    fn numbered(&self, _n: u32) -> Option<usize> {
        None
    }
    /// The number of the thread at `place`.
    fn number_of(&self, _place: usize) -> Option<u32> {
        None
    }
    /// The thread at `place` need not sleep on.
    fn wake(&self, place: usize);
    /// This one sleeps, `ms` at most.
    fn nap(&self, ms: u32);
    /// What the stylus or a key did, the oldest not yet given.
    fn input(&self) -> Option<Input>;
    /// How wide and high the program's screen is.
    fn screen(&self) -> (i32, i32);
    /// `part` of its screen put on the glass, or sent on its way there.
    fn show(&self, s: Screen, part: Rect);
    /// Waits until it is there: the program may draw over it.
    fn down(&self) {}
    /// Which way its picture is held (`rp_hal_user::PICTURE_HELD`).
    fn held(&self, _way: u32) {}
    /// The way last said.
    fn way(&self) -> u32 {
        1
    }
    /// `n` pixels of the glass itself from (`x`, `y`) on, over the program's
    /// screen: the frame counter's. No recording has them.
    fn tag(&self, _x: i32, _y: i32, _row: &[u16]) {}
    /// What the counter shows from now on: a recording has the number, and
    /// the PC draws the tag.
    fn counted(&self, _fps: u32) {}
    /// All of a picture is on the glass, the tag too: a recording may take its
    /// time now.
    fn seen(&self) {}
    /// A stream of sound: `rate` frames a second of 1 or 2 `channels`.
    fn voice(&self, rate: u32, channels: u32) -> Option<u32>;
    /// It ends, whatever of it wasn't heard yet.
    fn voice_end(&self, v: u32);
    /// How loud it is; 32,768 is as it was given.
    fn voice_loud(&self, v: u32, loud: u32);
    /// It stands still, or goes on.
    fn voice_hold(&self, v: u32, still: bool);
    /// How it goes; nothing for one that ended.
    fn heard(&self, v: u32) -> Heard;
    /// `samples` after what it has, no more than its room.
    fn say(&self, v: u32, samples: &[i16]);
    /// The sound mixed on; how many ms until it must be again.
    fn mix(&self) -> u32;
    /// A thread of the program's that does [`wave::feed`]; whether there
    /// is one.
    fn keep_going(&self) -> bool;
    /// The 2700G taken for the program's 3D frames: where its texture
    /// memory lies, as the chip names it, and its bytes. None: there is no
    /// 3D here.
    fn solid(&self) -> Option<(u32, u32)>;
    /// Texels written `at` bytes into that memory.
    fn texels(&self, at: u32, texels: &[u16]);
    /// Texels read back from there.
    fn texels_back(&self, at: u32, to: &mut [u16]);
    /// Whether what is read is put on a tape, or comes from one: every
    /// reading the same then, whatever the answer needs of it.
    fn told(&self) -> bool {
        false
    }
    /// A 3D frame's words (`ports/include/retropane.h`), drawn and shown
    /// while the program goes on; the one before is drawn already.
    fn frame(&self, words: &[u32]);
    /// Whether the frames a second are to be on the program's picture.
    fn shows_fps(&self) -> bool {
        false
    }
    /// At its top left, not its top right.
    fn fps_left(&self) -> bool {
        false
    }
    /// The next words of the frame being made to the chip, as many as go
    /// without a wait: how many went ([`Self::frame`] is given the rest).
    fn pour(&self, _words: &[u32]) -> usize {
        0
    }
    /// Waits until the last frame is drawn.
    fn drawn(&self);
    /// Row `y` of the program's picture on the glass, in the glass's pixels.
    fn glass(&self, y: usize, to: &mut [u16]);
    /// Row `y` of the picture that can go over it.
    fn over(&self, y: usize, row: &[u16]);
    /// That one shown, or the program's own again.
    fn front(&self, on: bool);
    /// A line of the run log: `what` and a number.
    fn note(&self, what: &str, n: u32);
    /// Whether the desk has a [`tape::Tape`] (asked at every call, so not
    /// by a look there).
    fn taping(&self) -> bool;
    /// The tape has a piece ready ([`tape::reel::PIECE`]): to the card.
    fn reel(&self);
}

/// One call: its arguments and the machine.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    /// The machine it is on.
    pub m: &'a dyn Machine,
    args: u32,
}

/// A function here: its answer in `r0`, a long one's in `r0` and `r1`.
pub type Fun = fn(&Cx<'_>) -> u64;

impl<'a> Cx<'a> {
    /// A call whose arguments lie at `args`, one word after another (a
    /// long one is two, with no gap before it).
    #[must_use]
    pub const fn new(m: &'a dyn Machine, args: u32) -> Self {
        Self { m, args }
    }

    /// Argument word `i`.
    #[must_use]
    pub fn n(&self, i: u32) -> u32 {
        self.word(self.args + 4 * i)
    }

    /// The same, signed.
    #[must_use]
    pub fn i(&self, i: u32) -> i32 {
        self.n(i).cast_signed()
    }

    /// A `float`.
    #[must_use]
    pub fn f(&self, i: u32) -> f32 {
        f32::from_bits(self.n(i))
    }

    /// Two words, the low one first.
    #[must_use]
    pub fn long(&self, i: u32) -> u64 {
        u64::from(self.n(i)) | u64::from(self.n(i + 1)) << 32
    }

    /// A `double`.
    #[must_use]
    pub fn d(&self, i: u32) -> f64 {
        f64::from_bits(self.long(i))
    }

    /// Where argument word `i` lies: a list's start.
    #[must_use]
    pub const fn at(&self, i: u32) -> u32 {
        self.args + 4 * i
    }

    /// The word at `at`.
    #[must_use]
    pub fn word(&self, at: u32) -> u32 {
        self.m.word(at)
    }

    /// The half word at `at`.
    #[must_use]
    pub fn half(&self, at: u32) -> u16 {
        let mut b = [0; 2];
        self.m.read(at, &mut b);
        u16::from_le_bytes(b)
    }

    /// The byte at `at`.
    #[must_use]
    pub fn byte(&self, at: u32) -> u8 {
        let mut b = [0];
        self.m.read(at, &mut b);
        b[0]
    }

    /// `N` words from `at`.
    #[must_use]
    pub fn words<const N: usize>(&self, at: u32) -> [u32; N] {
        core::array::from_fn(|k| self.word(at + 4 * k as u32))
    }

    /// `v` put at `at`, unless that is null.
    pub fn put(&self, at: u32, v: &[u32]) {
        if at != 0 {
            for (k, w) in v.iter().enumerate() {
                self.m.write(at + 4 * k as u32, &w.to_le_bytes());
            }
        }
    }

    /// A string of bytes, without its end; null is an empty one.
    #[must_use]
    pub fn text(&self, at: u32) -> Vec<u8> {
        let mut s = Vec::new();
        if at != 0 {
            while let c @ 1.. = self.byte(at + s.len() as u32) {
                s.push(c);
            }
        }
        s
    }

    /// A wide string, without its end; null is an empty one.
    #[must_use]
    pub fn wide(&self, at: u32) -> Vec<u16> {
        let mut s = Vec::new();
        if at != 0 {
            while let c @ 1.. = self.half(at + 2 * s.len() as u32) {
                s.push(c);
            }
        }
        s
    }

    /// `s` and its end put at `at`, no more than `room` characters in all:
    /// how many went, without the end.
    pub fn put_wide(&self, at: u32, room: usize, s: &[u16]) -> usize {
        let Some(most) = room.checked_sub(1).filter(|_| at != 0) else {
            return 0;
        };
        let n = s.len().min(most);
        for (k, c) in s[..n].iter().chain(&[0]).enumerate() {
            self.m.write(at + 2 * k as u32, &c.to_le_bytes());
        }
        n
    }

    /// Memory of the program's own (`malloc`'s); 0: there is none.
    #[must_use]
    pub fn alloc(&self, len: u32) -> u32 {
        self.m.system(Sys::Malloc, [len, 0, 0, 0])
    }

    /// The same given back.
    pub fn free(&self, at: u32) {
        self.m.system(Sys::Free, [at, 0, 0, 0]);
    }
}

/// Makes a library's two lists out of one: what each function is found by,
/// in the order it is looked up, and the functions, in the order written.
/// The names are checked against the published list and stay out of the
/// device.
macro_rules! library {
    // Those a program calls now and then, not each frame: built small, or
    // the runner is past its room (520,192 bytes loaded on the X51v).
    (small $dll:expr, $list:ident, $funs:ident, $from:expr, { $($name:literal => $f:expr,)+ }) => {
        $crate::sys::library!($dll, $list, $funs, $from, { $($name => {
            #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
            fn small(c: &$crate::sys::Cx<'_>) -> u64 {
                let f: $crate::sys::Fun = $f;
                f(c)
            }
            small
        },)+ });
    };
    ($dll:expr, $list:ident, $funs:ident, $from:expr, { $($name:literal => $f:expr,)+ }) => {
        /// What finds each.
        pub static $list: [rp_ce_api::Entry<u16>; [$($name),+].len()] = {
            let names = [$($name),+];
            let mut list = [rp_ce_api::entry($dll, names[0], $from); [$($name),+].len()];
            let mut i = 1;
            while i < names.len() {
                list[i] = rp_ce_api::entry($dll, names[i], $from + i as u16);
                i += 1;
            }
            rp_ce_api::sorted(list)
        };
        /// The functions.
        pub static $funs: [$crate::sys::Fun; [$($name),+].len()] = [$($f),+];
    };
}
pub(crate) use library;

/// Every library here: which, what finds its functions, and they.
type Part = (Dll, &'static [Entry<u16>], &'static [Fun]);
static PARTS: [Part; 42] = [
    (Dll::Imgdecmp, &pictures::LIST, &pictures::FUNS),
    (Dll::Coredll, &pictures::files::LIST, &pictures::files::FUNS),
    (
        Dll::Aygshell,
        &pictures::files::shell::LIST,
        &pictures::files::shell::FUNS,
    ),
    (Dll::Wininet, &pictures::none::LIST, &pictures::none::FUNS),
    (
        Dll::Sms,
        &pictures::none::sms::LIST,
        &pictures::none::sms::FUNS,
    ),
    (Dll::Coredll, &crt::LIST, &crt::FUNS),
    (Dll::Coredll, &user::LIST, &user::FUNS),
    (Dll::Coredll, &gdi::LIST, &gdi::FUNS),
    (Dll::Coredll, &res::LIST, &res::FUNS),
    (Dll::Coredll, &reg::LIST, &reg::FUNS),
    (Dll::Coredll, &wave::LIST, &wave::FUNS),
    (Dll::Gx, &gx::LIST, &gx::FUNS),
    (Dll::Aygshell, &gx::shell::LIST, &gx::shell::FUNS),
    (Dll::Commctrl, &gx::controls::LIST, &gx::controls::FUNS),
    (Dll::Ceshell, &gx::folder::LIST, &gx::folder::FUNS),
    (Dll::Gles, &gles::LIST, &gles::FUNS),
    (Dll::Coredll, &clock::LIST, &clock::FUNS),
    (Dll::Coredll, &dialog::LIST, &dialog::FUNS),
    (Dll::Ws2, &net::LIST, &net::FUNS),
    (Dll::Winsock, &net::winsock::LIST, &net::winsock::FUNS),
    (Dll::Coredll, &answers::LIST, &answers::FUNS),
    (Dll::Mmtimer, &answers::timer::LIST, &answers::timer::FUNS),
    (Dll::Coredll, &menu::LIST, &menu::FUNS),
    (
        Dll::Coredll,
        &gx::folder::known::LIST,
        &gx::folder::known::FUNS,
    ),
    (Dll::Coredll, &play::LIST, &play::FUNS),
    (Dll::Coredll, &images::LIST, &images::FUNS),
    (Dll::Aygshell, &menu::shell::LIST, &menu::shell::FUNS),
    (Dll::Ole32, &answers::ole::LIST, &answers::ole::FUNS),
    (Dll::NotePrj, &answers::note::LIST, &answers::note::FUNS),
    (Dll::Coredll, &more::LIST, &more::FUNS),
    (Dll::Aygshell, &more::shell::LIST, &more::shell::FUNS),
    (Dll::Commctrl, &more::bars::LIST, &more::bars::FUNS),
    (Dll::Wininet, &more::web::LIST, &more::web::FUNS),
    (Dll::Cellcore, &more::phone::LIST, &more::phone::FUNS),
    (Dll::Urlmon, &more::urls::LIST, &more::urls::FUNS),
    (Dll::Iphlpapi, &more::net::LIST, &more::net::FUNS),
    (Dll::Toolhelp, &more::others::LIST, &more::others::FUNS),
    (Dll::Oleaut32, &more::strings::LIST, &more::strings::FUNS),
    (Dll::Coredll, &few::LIST, &few::FUNS),
    (Dll::Commctrl, &few::bars::LIST, &few::bars::FUNS),
    (Dll::Wininet, &few::web::LIST, &few::web::FUNS),
    (Dll::Ole32, &few::names::LIST, &few::names::FUNS),
];

/// Which function `key` of `dll` is, for [`answer`].
#[must_use]
pub fn find(dll: Dll, key: Key<'_>) -> Option<usize> {
    let mut before = 0;
    for (d, list, funs) in PARTS {
        if d == dll
            && let Some(at) = Library::new(d, list).find(key)
        {
            return Some(before + usize::from(at));
        }
        before += funs.len();
    }
    None
}

/// Whether any function of `dll` is here.
#[must_use]
pub fn has(dll: Dll) -> bool {
    PARTS.iter().any(|p| p.0 == dll)
}

/// How many functions there are.
#[must_use]
pub fn count() -> usize {
    PARTS.iter().map(|p| p.2.len()).sum()
}

/// The name of function `which`; for the emulator's log alone, since the
/// X51v's file doesn't carry the names ([`crate::solid::FOR_THE_MODEL`]).
#[must_use]
pub fn name(which: usize) -> Option<&'static str> {
    let mut before = 0;
    for (dll, list, funs) in PARTS {
        let at = which.checked_sub(before)?;
        if at < funs.len() {
            let list = Library::new(dll, list);
            let named = |f: &&(&str, u16)| {
                list.find(Key::Name(f.0.as_bytes())).map(usize::from) == Some(at)
            };
            return dll.functions().iter().find(named).map(|f| f.0);
        }
        before += funs.len();
    }
    None
}

/// Function `which`, called with its arguments at `args`.
pub fn answer(m: &dyn Machine, mut which: usize, args: u32) -> u64 {
    for (dll, _, funs) in PARTS {
        if let Some(f) = funs.get(which) {
            if m.taping() {
                let solid = (dll == Dll::Gles).then_some(which);
                return tape::taped(m, solid, |m| f(&Cx::new(m, args)));
            }
            return f(&Cx::new(m, args));
        }
        which -= funs.len();
    }
    // (no program's: our own thread's, [`Machine::keep_going`])
    if which == 0 {
        wave::feed(&Cx::new(m, args))
    } else {
        0
    }
}

#[cfg(any(test, feature = "pretend"))]
#[allow(
    missing_docs,
    clippy::all,
    clippy::pedantic,
    reason = "for tests alone"
)]
pub mod pretend;

#[cfg(test)]
mod names {
    use super::*;

    #[test]
    fn every_function_has_the_name_it_is_found_by() {
        for which in 0..count() {
            let name = name(which).unwrap_or_else(|| panic!("function {which} has no name"));
            let found = |dll| find(dll, Key::Name(name.as_bytes())) == Some(which);
            assert!(PARTS.iter().any(|p| found(p.0)), "{which}: {name}");
        }
        assert_eq!(name(count()), None);
    }
}
