//! A program's inputs on tape (R624, the owner 2026-12-08: "I don't want to
//! have to update the screen recorder app every time we add more ... game
//! support, I want it to just work with all game options for both audio
//! and video"; screen-capture.md "One recorder for every program").
//!
//! Every port reaches the device through one interface, [`Sys`]. What a
//! program does is fixed by its code and by what those calls answered: the
//! clock, the pad and stylus, the sound's clock, how much a file read gave.
//! [`Taped`] wraps the device's [`Sys`] and writes each of those answers to
//! a tape; [`Replay`] gives them back, call by call, on the PC, where the
//! same program built for the PC runs against the same card's files. Its
//! pictures and its sound are then made by the program itself, at full
//! quality, with no code of the recorder's for any one game.
//!
//! Iterate: the usual recorder keeps the screen and the mixed sound (Game
//! Bar, ShadowPlay, Android), and a game recorder keeps an engine's own
//! demo; the screen is 1.1 MB/s here for Half-Life at the 2700G driver
//! (R624's measurement, against the card's 1.7 MB/s), and a demo exists
//! only where an engine wrote one. The tape is a few bytes a call (the
//! clock as its step from the last read: Half-Life reads it 29 times a
//! frame), works for every program on the interface, and a replay that
//! leaves the tape's path says so at the call where it did.
//!
//! What is not on tape, because the PC answers it the same: memory
//! (`grow`, `big_*`: addresses differ and nothing depends on them),
//! modules, the console's writes, the screen's set-up. File contents are
//! the card's; only how the calls came out is kept, and a file that
//! changed since is found by its calls answering differently.
//!
//! The format: a header ([`MAGIC`]), then one record a call: its [`Call`]
//! byte, then its answer. Numbers are LEB128; signed ones zigzagged.
//! A result is `0` for `Err` followed by the errno, or `1` followed by the
//! value. A time is its step from the tape's last time (zigzagged: the
//! clock and `now_us` are one stream).

use rp_hal_cabi::{Errno, Event, FileStat, Gfx, Module, Sys};

/// The tape's first bytes: `RPIN` and its version.
pub const MAGIC: [u8; 5] = *b"RPIN\x01";

/// Which call a record answers. A replay checks each call against its
/// record, so a program that took another path stops at the first call
/// that differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Call {
    /// `now_us` or `clock_us`: a time.
    Time = 1,
    /// `input_poll`: none (`0`), an event (`1` and its fields), or an error.
    Poll = 2,
    /// `input_open`.
    InputOpen = 3,
    /// `snd_open`.
    SndOpen = 4,
    /// `snd_room`.
    SndRoom = 5,
    /// `snd_write`: how many samples were taken.
    SndWrite = 6,
    /// `snd_played`.
    SndPlayed = 7,
    /// `snd_close`.
    SndClose = 8,
    /// `read`: how many bytes were given.
    Read = 9,
    /// `write`: how many bytes were taken.
    Write = 10,
    /// `open`: the handle.
    Open = 11,
    /// `close`.
    Close = 12,
    /// `seek`: where it went.
    Seek = 13,
    /// `stat`: folder, size, modified.
    Stat = 14,
    /// `dir_open`.
    DirOpen = 15,
    /// `dir_next`: none, or the name's length and folder.
    DirNext = 16,
    /// `remove`, `mkdir`, `rename`, `sync`, `chdir`: done or not.
    Done = 17,
    /// `dup`.
    Dup = 18,
    /// `gfx_frame`: taken or not (the device's chip refusing one).
    GfxFrame = 19,
    /// `gfx_wait`.
    GfxWait = 20,
    /// The program's command line, first on the tape: how many words,
    /// then each word's length and bytes ([`Taped::args`]).
    Args = 21,
}

impl Call {
    fn from_u8(b: u8) -> Option<Self> {
        use Call::*;
        Some(match b {
            1 => Time,
            2 => Poll,
            3 => InputOpen,
            4 => SndOpen,
            5 => SndRoom,
            6 => SndWrite,
            7 => SndPlayed,
            8 => SndClose,
            9 => Read,
            10 => Write,
            11 => Open,
            12 => Close,
            13 => Seek,
            14 => Stat,
            15 => DirOpen,
            16 => DirNext,
            17 => Done,
            18 => Dup,
            19 => GfxFrame,
            20 => GfxWait,
            21 => Args,
            _ => return None,
        })
    }
}

/// The calls whose results are the card's (the same on the PC's copy of
/// it) or the screen's waits: taped only with [`Taped::keeping_files`]. A
/// frame handed over (`GfxFrame`) always is: the replay's step from one
/// frame's answers to the next's.
const fn is_file_call(c: Call) -> bool {
    matches!(
        c,
        Call::Read
            | Call::Write
            | Call::Open
            | Call::Close
            | Call::Seek
            | Call::Stat
            | Call::DirOpen
            | Call::DirNext
            | Call::Done
            | Call::Dup
            | Call::GfxWait
    )
}

fn errno_from(v: u64) -> Errno {
    match v {
        2 => Errno::NoEntry,
        5 => Errno::Io,
        9 => Errno::BadHandle,
        12 => Errno::NoMemory,
        16 => Errno::Busy,
        24 => Errno::NoHandle,
        28 => Errno::NoSpace,
        88 => Errno::NoSys,
        133 => Errno::Stale,
        _ => Errno::Invalid,
    }
}

const fn zig(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

const fn unzig(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// Where a tape goes: a file written through the device's own [`Sys`]
/// ([`FileOut`]), or memory in a test.
pub trait TapeOut {
    /// Keeps `bytes` (a whole record each call), `sys` the device's own
    /// (its writes never taped). A tape that can't keep them stops itself
    /// ([`Taped::full`]); the program goes on untaped.
    fn put(&mut self, sys: &mut dyn Sys, bytes: &[u8]) -> bool;

    /// The tape ends: what is held goes out, the file closes.
    fn finish(&mut self, _sys: &mut dyn Sys) -> bool {
        true
    }
}

/// A tape into a file of the card (`.rpin`, streamed by the file layer:
/// [`crate::files::Files::stream`]), a sector's worth at a time.
pub struct FileOut {
    fd: i32,
    held: [u8; 512],
    n: usize,
}

impl FileOut {
    /// Into the file `fd`, opened for writing.
    #[must_use]
    pub const fn new(fd: i32) -> Self {
        Self {
            fd,
            held: [0; 512],
            n: 0,
        }
    }

    fn flush(&mut self, sys: &mut dyn Sys) -> bool {
        let ok = self.n == 0 || sys.write(self.fd, &self.held[..self.n]) == Ok(self.n);
        self.n = 0;
        ok
    }
}

impl TapeOut for FileOut {
    fn put(&mut self, sys: &mut dyn Sys, bytes: &[u8]) -> bool {
        if self.n + bytes.len() > self.held.len() && !self.flush(sys) {
            return false;
        }
        self.held[self.n..self.n + bytes.len()].copy_from_slice(bytes);
        self.n += bytes.len();
        true
    }

    fn finish(&mut self, sys: &mut dyn Sys) -> bool {
        let ok = self.flush(sys);
        sys.close(self.fd).is_ok() && ok
    }
}

/// One record built before it goes out (the longest is an event's: 1 +
/// 1 + 4 bytes + two 3-byte and one 10-byte number).
struct Rec {
    b: [u8; 40],
    n: usize,
}

impl Rec {
    const fn new(call: Call) -> Self {
        let mut b = [0u8; 40];
        b[0] = call as u8;
        Self { b, n: 1 }
    }

    fn num(&mut self, mut v: u64) -> &mut Self {
        loop {
            let low = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                self.b[self.n] = low;
                self.n += 1;
                return self;
            }
            self.b[self.n] = low | 0x80;
            self.n += 1;
        }
    }

    fn result(&mut self, r: Result<u64, Errno>) -> &mut Self {
        match r {
            Ok(v) => self.num(1).num(v),
            Err(e) => self.num(0).num(e as i32 as u64),
        }
    }
}

/// The device's [`Sys`] with every answer that decides what the program
/// does written to a tape on its way back.
pub struct Taped<'a, O: TapeOut> {
    inner: &'a mut dyn Sys,
    out: O,
    last_us: u64,
    full: bool,
    started: bool,
    records: u64,
    bytes: u64,
    files: bool,
    /// The saves' folder and the tape's own: each save kept there as it
    /// was when the sitting first touched it (7h2).
    saves: (&'a [u8], &'a [u8]),
}

impl<'a, O: TapeOut> Taped<'a, O> {
    /// `inner` taped into `out`.
    pub fn new(inner: &'a mut dyn Sys, out: O) -> Self {
        Self {
            inner,
            out,
            last_us: 0,
            full: false,
            started: false,
            records: 0,
            bytes: 0,
            files: false,
            saves: (&[], &[]),
        }
    }

    /// Each save in `from` kept in `to` (the tape's own folder) as it was
    /// when the sitting first touched it: the tape holds only how a file
    /// read came out, and the game overwrites its saves as it plays, so a
    /// replay starts from these (the roadmap's 7h2).
    #[must_use]
    pub const fn keeping_saves(mut self, from: &'a [u8], to: &'a [u8]) -> Self {
        self.saves = (from, to);
        self
    }

    /// The file calls' results taped too (a replay that checks them call
    /// for call: the tests, a look at a play that left its tape). Not on
    /// the device: the PC's replay takes only what decides the play, and
    /// a level's load is a hundred thousand file calls (R624's first
    /// emulator tape: 116 thousand of its 141 thousand records).
    #[must_use]
    pub const fn keeping_files(mut self) -> Self {
        self.files = true;
        self
    }

    /// The program's command line, before its first call: the replay runs
    /// with the words the device ran (the hand-over that added some is
    /// gone by then, and `args.txt` may have changed).
    pub fn args(&mut self, words: &[&[u8]]) {
        let mut rec = Rec::new(Call::Args);
        rec.num(words.len() as u64);
        self.keep(&rec);
        for w in words {
            let mut len = Rec::new(Call::Args);
            len.n = 0;
            len.num(w.len() as u64);
            self.keep_raw(&len.b[..len.n]);
            for piece in w.chunks(512) {
                self.keep_raw(piece);
            }
        }
    }

    fn keep_raw(&mut self, bytes: &[u8]) {
        if !self.full && self.out.put(self.inner, bytes) {
            self.bytes += bytes.len() as u64;
        } else {
            self.full = true;
        }
    }

    /// Records and bytes kept so far.
    #[must_use]
    pub const fn kept(&self) -> (u64, u64) {
        (self.records, self.bytes)
    }

    /// The tape stopped: its out couldn't keep a record (the card full).
    #[must_use]
    pub const fn full(&self) -> bool {
        self.full
    }

    /// The tape ends (the program's end): its last records out, its file
    /// closed. Whether all of it was kept.
    pub fn finish(&mut self) -> bool {
        let ok = !self.full && self.out.finish(self.inner);
        self.full = true;
        ok
    }

    /// The tape's out, back.
    pub fn into_out(self) -> O {
        self.out
    }

    fn keep(&mut self, r: &Rec) {
        if self.full {
            return;
        }
        if !self.started {
            self.started = true;
            if !self.out.put(self.inner, &MAGIC) {
                self.full = true;
                return;
            }
        }
        if self.out.put(self.inner, &r.b[..r.n]) {
            self.records += 1;
            self.bytes += r.n as u64;
        } else {
            self.full = true;
        }
    }

    fn time(&mut self, us: u64) -> u64 {
        let mut r = Rec::new(Call::Time);
        r.num(zig(us.wrapping_sub(self.last_us) as i64));
        self.last_us = us;
        self.keep(&r);
        us
    }

    fn res<T: Copy>(
        &mut self,
        call: Call,
        r: Result<T, Errno>,
        as_u: impl Fn(T) -> u64,
    ) -> Result<T, Errno> {
        if self.files || !is_file_call(call) {
            let mut rec = Rec::new(call);
            rec.result(r.map(as_u));
            self.keep(&rec);
        }
        r
    }
}

impl<O: TapeOut> Sys for Taped<'_, O> {
    fn write(&mut self, fd: i32, bytes: &[u8]) -> Result<usize, Errno> {
        let r = self.inner.write(fd, bytes);
        if fd <= 2 {
            return r; // the console: the PC answers it the same
        }
        self.res(Call::Write, r, |n| n as u64)
    }

    fn read(&mut self, fd: i32, into: &mut [u8]) -> Result<usize, Errno> {
        let r = self.inner.read(fd, into);
        self.res(Call::Read, r, |n| n as u64)
    }

    fn open(&mut self, path: &[u8], flags: i32) -> Result<i32, Errno> {
        crate::bench::keep_first(self.inner, self.saves, path);
        let r = self.inner.open(path, flags);
        self.res(Call::Open, r, |fd| fd as u32 as u64)
    }

    fn close(&mut self, fd: i32) -> Result<(), Errno> {
        let r = self.inner.close(fd);
        self.res(Call::Close, r, |()| 0)
    }

    fn seek(&mut self, fd: i32, by: i64, whence: i32) -> Result<i64, Errno> {
        let r = self.inner.seek(fd, by, whence);
        self.res(Call::Seek, r, |at| at as u64)
    }

    fn remove(&mut self, path: &[u8]) -> Result<(), Errno> {
        crate::bench::keep_first(self.inner, self.saves, path);
        let r = self.inner.remove(path);
        self.res(Call::Done, r, |()| 0)
    }

    fn grow(&mut self, by: isize) -> Option<usize> {
        self.inner.grow(by)
    }

    fn big_alloc(&mut self, size: usize) -> Option<usize> {
        self.inner.big_alloc(size)
    }

    fn big_free(&mut self, at: usize) -> bool {
        self.inner.big_free(at)
    }

    fn big_size(&mut self, at: usize) -> usize {
        self.inner.big_size(at)
    }

    fn now_us(&mut self) -> u64 {
        let us = self.inner.now_us();
        self.time(us)
    }

    fn clock_us(&mut self) -> u64 {
        let us = self.inner.clock_us();
        self.time(us)
    }

    fn snd_open(&mut self, rate: u32, channels: u8) -> Result<(), Errno> {
        let r = self.inner.snd_open(rate, channels);
        self.res(Call::SndOpen, r, |()| 0)
    }

    fn snd_room(&mut self) -> Result<u32, Errno> {
        let r = self.inner.snd_room();
        self.res(Call::SndRoom, r, u64::from)
    }

    fn snd_write(&mut self, samples: &[i16]) -> Result<u32, Errno> {
        let r = self.inner.snd_write(samples);
        self.res(Call::SndWrite, r, u64::from)
    }

    fn snd_played(&mut self) -> Result<u64, Errno> {
        let r = self.inner.snd_played();
        self.res(Call::SndPlayed, r, |v| v)
    }

    fn snd_close(&mut self) -> Result<(), Errno> {
        let r = self.inner.snd_close();
        self.res(Call::SndClose, r, |()| 0)
    }

    fn stat(&mut self, path: &[u8]) -> Result<FileStat, Errno> {
        let r = self.inner.stat(path);
        if !self.files {
            return r;
        }
        let mut rec = Rec::new(Call::Stat);
        match r {
            Ok(s) => {
                rec.num(1)
                    .num(u64::from(s.folder))
                    .num(s.size)
                    .num(zig(s.modified));
            }
            Err(e) => {
                rec.num(0).num(e as i32 as u64);
            }
        }
        self.keep(&rec);
        r
    }

    fn dir_open(&mut self, path: &[u8]) -> Result<i32, Errno> {
        let r = self.inner.dir_open(path);
        self.res(Call::DirOpen, r, |fd| fd as u32 as u64)
    }

    fn dir_next(&mut self, fd: i32, name: &mut [u8]) -> Result<Option<(usize, bool)>, Errno> {
        let r = self.inner.dir_next(fd, name);
        self.res(Call::DirNext, r, |o| {
            o.map_or(0, |(n, folder)| ((n as u64) << 1 | u64::from(folder)) + 1)
        })
    }

    fn mkdir(&mut self, path: &[u8]) -> Result<(), Errno> {
        let r = self.inner.mkdir(path);
        self.res(Call::Done, r, |()| 0)
    }

    fn rename(&mut self, from: &[u8], to: &[u8]) -> Result<(), Errno> {
        crate::bench::keep_first(self.inner, self.saves, from);
        crate::bench::keep_first(self.inner, self.saves, to);
        let r = self.inner.rename(from, to);
        self.res(Call::Done, r, |()| 0)
    }

    fn dup(&mut self, fd: i32) -> Result<i32, Errno> {
        let r = self.inner.dup(fd);
        self.res(Call::Dup, r, |fd| fd as u32 as u64)
    }

    fn chdir(&mut self, path: &[u8]) -> Result<(), Errno> {
        let r = self.inner.chdir(path);
        self.res(Call::Done, r, |()| 0)
    }

    fn cwd(&mut self, into: &mut [u8]) -> Option<usize> {
        self.inner.cwd(into)
    }

    fn sync(&mut self, fd: i32) -> Result<(), Errno> {
        let r = self.inner.sync(fd);
        self.res(Call::Done, r, |()| 0)
    }

    fn input_open(&mut self, turn: u8) -> Result<(), Errno> {
        let r = self.inner.input_open(turn);
        self.res(Call::InputOpen, r, |()| 0)
    }

    // R925: the controller passed through, not taped (a game's video
    // plays its demo, not the tape: R921)
    fn pad_read(&mut self) -> Result<Option<rp_hal_cabi::Pad>, Errno> {
        self.inner.pad_read()
    }

    fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
        let r = self.inner.input_poll();
        let mut rec = Rec::new(Call::Poll);
        match r {
            Ok(None) => {
                rec.num(1).num(0);
            }
            Ok(Some(e)) => {
                rec.num(1)
                    .num(1)
                    .num(u64::from(e.kind))
                    .num(u64::from(e.code))
                    .num(u64::from(e.down))
                    .num(zig(i64::from(e.x)))
                    .num(zig(i64::from(e.y)))
                    .num(zig(e.time_us.wrapping_sub(self.last_us) as i64));
            }
            Err(e) => {
                rec.num(0).num(e as i32 as u64);
            }
        }
        self.keep(&rec);
        r
    }

    fn gfx_open(&mut self) -> Result<Gfx, Errno> {
        self.inner.gfx_open()
    }

    fn gfx_frame(&mut self, parts: &[&[u32]]) -> Result<(), Errno> {
        let r = self.inner.gfx_frame(parts);
        self.res(Call::GfxFrame, r, |()| 0)
    }

    fn gfx_wait(&mut self) -> Result<(), Errno> {
        let r = self.inner.gfx_wait();
        self.res(Call::GfxWait, r, |()| 0)
    }

    fn gfx_quiet(&mut self, hold: bool) -> bool {
        self.inner.gfx_quiet(hold)
    }

    fn gfx_look(&mut self, level: u8) -> bool {
        self.inner.gfx_look(level)
    }

    fn screen_pump(&mut self) {
        self.inner.screen_pump();
    }

    fn gfx_close(&mut self) -> Result<(), Errno> {
        self.inner.gfx_close()
    }

    fn code_hint(&mut self, hot: bool) {
        self.inner.code_hint(hot);
    }

    fn module_load(&mut self, name: &[u8]) -> Result<Module, Errno> {
        self.inner.module_load(name)
    }

    fn module_free(&mut self, handle: usize) -> Result<(), Errno> {
        self.inner.module_free(handle)
    }

    fn module_find(&mut self, handle: usize, name: &[u8]) -> Result<usize, Errno> {
        self.inner.module_find(handle, name)
    }

    fn module_name(&mut self, handle: usize, function: usize) -> Result<usize, Errno> {
        self.inner.module_name(handle, function)
    }

    fn module_reason(&mut self) -> &'static core::ffi::CStr {
        self.inner.module_reason()
    }

    fn end(&mut self) {
        // The tape's last records and its close before the system's own
        // end, which sends what the card still owes (R431); then said in
        // the run's log.
        let whole = !self.full;
        let ok = whole && self.finish();
        let mut line = [0u8; 96];
        let n = say(&mut line, self.records, self.bytes, ok);
        let _ = self.inner.write(2, &line[..n]);
        self.inner.end();
    }
}

/// The tape's line for the run's log into `out` (its records, its bytes,
/// whether it was kept whole).
fn say(out: &mut [u8; 96], records: u64, bytes: u64, ok: bool) -> usize {
    let mut n = 0;
    let mut put = |b: &[u8]| {
        out[n..n + b.len()].copy_from_slice(b);
        n += b.len();
    };
    let mut num = [0u8; 20];
    let mut dec = |mut v: u64| -> ([u8; 20], usize) {
        let mut k = num.len();
        loop {
            k -= 1;
            num[k] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        let mut d = [0u8; 20];
        d[..num.len() - k].copy_from_slice(&num[k..]);
        (d, num.len() - k)
    };
    put(b"tape: R624: ");
    let (d, k) = dec(records);
    put(&d[..k]);
    put(b" records, ");
    let (d, k) = dec(bytes);
    put(&d[..k]);
    put(if ok {
        b" bytes, kept\n"
    } else {
        b" bytes, cut short\n"
    });
    n
}

/// One record and its answer ([`Replay::next_record`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    /// A time read.
    Time(u64),
    /// A poll's answer.
    Poll(Result<Option<Event>, Errno>),
    /// A `stat`'s.
    Stat(Result<FileStat, Errno>),
    /// A `dir_next`'s.
    DirNext(Result<Option<(usize, bool)>, Errno>),
    /// The command line (read with [`Replay::args`] from the start).
    Args,
    /// Any other call's: a count, handle, place, or 0 for done.
    Answer(Call, Result<u64, Errno>),
}

/// Where a replay left its tape: the record's place, the call the program
/// made and the one the tape holds there (`None`: the tape had ended or
/// was damaged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    /// The record's offset in the tape.
    pub at: usize,
    /// The call the program made.
    pub made: Call,
    /// The tape's call there.
    pub taped: Option<Call>,
}

/// A tape played back: each answer for the call that asks for it.
pub struct Replay<'t> {
    t: &'t [u8],
    p: usize,
    last_us: u64,
    left: Option<Left>,
}

impl<'t> Replay<'t> {
    /// `tape` from its start; `None` without its header.
    #[must_use]
    pub fn new(tape: &'t [u8]) -> Option<Self> {
        (tape.get(..MAGIC.len()) == Some(&MAGIC[..])).then_some(Self {
            t: tape,
            p: MAGIC.len(),
            last_us: 0,
            left: None,
        })
    }

    /// Where the program first left the tape, if it did.
    #[must_use]
    pub const fn left(&self) -> Option<Left> {
        self.left
    }

    /// Every record read.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.p >= self.t.len()
    }

    fn num(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.t.get(self.p)?;
            self.p += 1;
            v |= u64::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// The next record's call, if it is `call`; else the replay has left
    /// the tape (kept in [`Self::left`]) and every later call gets `None`.
    fn take(&mut self, call: Call) -> Option<()> {
        if self.left.is_some() {
            return None;
        }
        let at = self.p;
        let taped = self.t.get(at).copied().and_then(Call::from_u8);
        if taped == Some(call) {
            self.p += 1;
            return Some(());
        }
        self.left = Some(Left {
            at,
            made: call,
            taped,
        });
        None
    }

    fn result(&mut self, call: Call) -> Option<Result<u64, Errno>> {
        self.take(call)?;
        Some(match self.num()? {
            0 => Err(errno_from(self.num()?)),
            _ => Ok(self.num()?),
        })
    }

    /// A time (`now_us`, `clock_us`).
    pub fn time(&mut self) -> Option<u64> {
        self.take(Call::Time)?;
        self.last_us = self.last_us.wrapping_add(unzig(self.num()?) as u64);
        Some(self.last_us)
    }

    /// `input_poll`'s answer.
    pub fn poll(&mut self) -> Option<Result<Option<Event>, Errno>> {
        self.take(Call::Poll)?;
        if self.num()? == 0 {
            return Some(Err(errno_from(self.num()?)));
        }
        if self.num()? == 0 {
            return Some(Ok(None));
        }
        let kind = self.num()? as u8;
        let code = self.num()? as u8;
        let down = self.num()? as u8;
        let x = unzig(self.num()?) as i16;
        let y = unzig(self.num()?) as i16;
        let time_us = self.last_us.wrapping_add(unzig(self.num()?) as u64);
        Some(Ok(Some(Event {
            kind,
            code,
            down,
            pad: 0,
            x,
            y,
            time_us,
        })))
    }

    /// The command line the device ran, if the tape starts with it.
    pub fn args(&mut self) -> Option<alloc_free::Words<'t>> {
        self.take(Call::Args)?;
        let n = self.num()?;
        let from = self.p;
        for _ in 0..n {
            let len = usize::try_from(self.num()?).ok()?;
            self.p = self.p.checked_add(len).filter(|&e| e <= self.t.len())?;
        }
        Some(alloc_free::Words {
            t: &self.t[from..self.p],
            left: n,
        })
    }

    /// `stat`'s answer.
    pub fn stat(&mut self) -> Option<Result<FileStat, Errno>> {
        self.take(Call::Stat)?;
        if self.num()? == 0 {
            return Some(Err(errno_from(self.num()?)));
        }
        Some(Ok(FileStat {
            folder: self.num()? != 0,
            size: self.num()?,
            modified: unzig(self.num()?),
        }))
    }

    /// `dir_next`'s answer: the name's length and folder (the name itself
    /// is the card's).
    pub fn dir_next(&mut self) -> Option<Result<Option<(usize, bool)>, Errno>> {
        Some(
            self.result(Call::DirNext)?
                .map(|v| (v != 0).then(|| (((v - 1) >> 1) as usize, (v - 1) & 1 == 1))),
        )
    }

    /// The next record with its answer, whatever its call (a replay that
    /// takes each kind in its own order: R624's PC player, whose C library
    /// reaches the files by another path than the device's). `None` at the
    /// end or at a damaged record.
    pub fn next_record(&mut self) -> Option<Record> {
        let c = Call::from_u8(*self.t.get(self.p)?)?;
        Some(match c {
            Call::Time => Record::Time(self.time()?),
            Call::Poll => Record::Poll(self.poll()?),
            Call::Stat => Record::Stat(self.stat()?),
            Call::DirNext => Record::DirNext(self.dir_next()?),
            Call::Args => {
                self.args()?;
                Record::Args
            }
            other => Record::Answer(other, self.answer(other)?),
        })
    }

    /// The next record, whatever its call, read past (a tape's check,
    /// its counts): its call and, for a poll, whether it held an event.
    /// `None` at the end or at a damaged record ([`Self::left`] says
    /// where).
    pub fn next_any(&mut self) -> Option<(Call, bool)> {
        let c = Call::from_u8(*self.t.get(self.p)?);
        let Some(c) = c else {
            self.left = Some(Left {
                at: self.p,
                made: Call::Args,
                taped: None,
            });
            return None;
        };
        let event = match c {
            Call::Time => self.time().map(|_| false),
            Call::Poll => self.poll().map(|p| matches!(p, Ok(Some(_)))),
            Call::Stat => self.stat().map(|_| false),
            Call::DirNext => self.dir_next().map(|_| false),
            Call::Args => self.args().map(|_| false),
            other => self.answer(other).map(|_| false),
        }?;
        Some((c, event))
    }

    /// Any other call's answer: a count, handle, place or `0` for done.
    pub fn answer(&mut self, call: Call) -> Option<Result<u64, Errno>> {
        self.result(call)
    }
}

/// Where a [`Stream`] reads its tape from, in order: a file of the card on
/// the X51v (the whole-campaign test's replay, hl-campaign-test.md), a
/// slice in a test.
pub trait Feed {
    /// The tape's next bytes into `buf`: how many (`0` at its end).
    fn read(&mut self, buf: &mut [u8]) -> usize;
}

/// The longest record but the command line: a call byte and at most nine
/// numbers of at most ten bytes each fall well inside it (a poll's is the
/// longest, about 25). A stream keeps this much ahead, so no record is cut
/// by a refill.
pub const RECORD_MAX: usize = 128;

/// A tape played back from a [`Feed`] through a window of `buf` (a few KiB:
/// a sitting's tape is several MB, and the game needs the RAM), answering
/// exactly as [`Replay`] answers the whole tape: each call runs `Replay`'s
/// own code over the window.
pub struct Stream<'b, F: Feed> {
    buf: &'b mut [u8],
    /// The window's bytes held, and where the next record starts in it.
    len: usize,
    p: usize,
    /// The feed gave its last byte.
    end: bool,
    last_us: u64,
    left: Option<Left>,
    /// The tape's offset of the window's first byte (for [`Left::at`]).
    base: usize,
    feed: F,
    /// Filler calls (the clock, the sound's place and room, a poll with
    /// no event) the game made more or fewer of than the sitting, skipped
    /// or answered without the tape ([`Self::lenient`]); counted.
    lenient: bool,
    /// Filler records of the tape read past.
    pub skipped: u32,
    /// Filler calls answered without the tape.
    pub filled: u32,
}

/// What a lenient stream does with the game's call (see [`Stream::lenient`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    /// The tape's next record is the call's: read it.
    Taped,
    /// A filler call the tape has no record for here: answer it without
    /// the tape.
    Fill,
}

impl<'b, F: Feed> Stream<'b, F> {
    /// The tape from `feed`, through `buf` (at least [`RECORD_MAX`] bytes
    /// past the command line); `None` without its header.
    pub fn new(mut feed: F, buf: &'b mut [u8]) -> Option<Self> {
        if buf.len() < MAGIC.len() + RECORD_MAX {
            return None;
        }
        let mut len = 0;
        while len < buf.len() {
            let n = feed.read(&mut buf[len..]);
            if n == 0 {
                break;
            }
            len += n;
        }
        (buf.get(..MAGIC.len()) == Some(&MAGIC[..])).then_some(Self {
            end: len < buf.len(),
            buf,
            len,
            p: MAGIC.len(),
            last_us: 0,
            left: None,
            base: 0,
            feed,
            lenient: false,
            skipped: 0,
            filled: 0,
        })
    }

    /// A replay that keeps to the tape through a game's small differences
    /// of timing (the whole-campaign test, R734): a map's load reads the
    /// clock and the sound's place a varying number of times (the card's
    /// speed, the memory's layout, the screen's pumps), and a strict replay
    /// left its tape there each time (2026-12-12). Filler records the game
    /// didn't ask for are read past (the clock's kept, so time goes on as
    /// taped); filler calls the tape has no record for are answered from
    /// the last (the clock stands still for them). A press is never read
    /// past: a poll that held an event, and any other call, still has to
    /// meet its own record.
    pub fn lenient(&mut self) {
        self.lenient = true;
    }

    /// The tape's next record's call and whether it is filler (`Time`,
    /// the sound's place, room or write, a poll with no event).
    fn peek(&mut self) -> Option<(Call, bool)> {
        self.run(|r| {
            let (p, us, left) = (r.p, r.last_us, r.left);
            let c = Call::from_u8(*r.t.get(r.p)?)?;
            let filler = match c {
                Call::Time | Call::SndRoom | Call::SndWrite | Call::SndPlayed => true,
                Call::Poll => matches!(r.poll(), Some(Ok(None))),
                _ => false,
            };
            (r.p, r.last_us, r.left) = (p, us, left);
            Some((c, filler))
        })
    }

    /// Before the game's `call` is answered (lenient only): filler
    /// records ahead of its own read past; `Fill` if the call is filler
    /// and its record isn't next.
    pub fn sync(&mut self, call: Call) -> Sync {
        if !self.lenient || self.left.is_some() {
            return Sync::Taped;
        }
        // at most a load's worth of filler records read past at once
        for _ in 0..4096 {
            match self.peek() {
                Some((c, _)) if c == call => return Sync::Taped,
                Some((_, true)) => {
                    if self.next_record().is_none() {
                        break;
                    }
                    self.skipped += 1;
                }
                _ => break,
            }
        }
        if matches!(
            call,
            Call::Time | Call::SndRoom | Call::SndWrite | Call::SndPlayed | Call::Poll
        ) {
            self.filled += 1;
            return Sync::Fill;
        }
        Sync::Taped
    }

    /// The last time the tape gave (a filler clock read's answer).
    #[must_use]
    pub const fn last_us(&self) -> u64 {
        self.last_us
    }

    /// At least [`RECORD_MAX`] bytes ahead, or all that is left: the read
    /// part let go, the rest moved to the front, the feed asked for more.
    fn fill(&mut self) {
        if self.end || self.len - self.p >= RECORD_MAX {
            return;
        }
        self.buf.copy_within(self.p..self.len, 0);
        self.base += self.p;
        self.len -= self.p;
        self.p = 0;
        while self.len < self.buf.len() {
            let n = self.feed.read(&mut self.buf[self.len..]);
            if n == 0 {
                self.end = true;
                break;
            }
            self.len += n;
        }
    }

    /// `f` run by [`Replay`] over the window, its place carried back.
    fn run<T>(&mut self, f: impl FnOnce(&mut Replay<'_>) -> T) -> T {
        self.fill();
        let mut r = Replay {
            t: &self.buf[..self.len],
            p: self.p,
            last_us: self.last_us,
            left: self.left,
        };
        let out = f(&mut r);
        self.p = r.p;
        self.last_us = r.last_us;
        if self.left.is_none()
            && let Some(mut l) = r.left
        {
            l.at += self.base;
            self.left = Some(l);
        }
        out
    }

    /// The feed (a replay reaches the device it reads the tape through).
    pub fn feed_mut(&mut self) -> &mut F {
        &mut self.feed
    }

    /// Where the program first left the tape, if it did (its offset in
    /// the whole tape).
    #[must_use]
    pub const fn left(&self) -> Option<Left> {
        self.left
    }

    /// Every record read.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.end && self.p >= self.len
    }

    /// A time (`now_us`, `clock_us`).
    pub fn time(&mut self) -> Option<u64> {
        self.run(|r| r.time())
    }

    /// `input_poll`'s answer.
    pub fn poll(&mut self) -> Option<Result<Option<Event>, Errno>> {
        self.run(|r| r.poll())
    }

    /// The command line, if the tape starts with it and it fits the
    /// window.
    pub fn args(&mut self) -> Option<alloc_free::Words<'_>> {
        self.fill();
        let mut r = Replay {
            t: &self.buf[..self.len],
            p: self.p,
            last_us: self.last_us,
            left: self.left,
        };
        let from = r.p;
        r.args()?;
        let to = r.p;
        if r.left.is_some() {
            return None;
        }
        self.p = to;
        // the words again, over the window as it stands
        let mut again = Replay {
            t: &self.buf[..self.len],
            p: from,
            last_us: 0,
            left: None,
        };
        again.args()
    }

    /// `stat`'s answer.
    pub fn stat(&mut self) -> Option<Result<FileStat, Errno>> {
        self.run(|r| r.stat())
    }

    /// `dir_next`'s answer.
    pub fn dir_next(&mut self) -> Option<Result<Option<(usize, bool)>, Errno>> {
        self.run(|r| r.dir_next())
    }

    /// Any other call's answer.
    pub fn answer(&mut self, call: Call) -> Option<Result<u64, Errno>> {
        self.run(|r| r.answer(call))
    }

    /// The next record with its answer, whatever its call (see
    /// [`Replay::next_record`]).
    pub fn next_record(&mut self) -> Option<Record> {
        self.run(|r| r.next_record())
    }

    /// The next record read past (see [`Replay::next_any`]).
    pub fn next_any(&mut self) -> Option<(Call, bool)> {
        self.run(|r| r.next_any())
    }
}

/// A [`Feed`] over a slice, in pieces of at most `step` bytes a read (the
/// tests' card: short reads at every edge).
pub struct SliceFeed<'s> {
    /// What is left to give.
    pub rest: &'s [u8],
    /// The most one read gives.
    pub step: usize,
}

impl Feed for SliceFeed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.rest.len()).min(self.step.max(1));
        buf[..n].copy_from_slice(&self.rest[..n]);
        self.rest = &self.rest[n..];
        n
    }
}

/// The command line's words read from a tape without a heap.
pub mod alloc_free {
    /// The words, one at a time.
    pub struct Words<'t> {
        pub(super) t: &'t [u8],
        pub(super) left: u64,
    }

    impl<'t> Iterator for Words<'t> {
        type Item = &'t [u8];

        fn next(&mut self) -> Option<&'t [u8]> {
            if self.left == 0 {
                return None;
            }
            self.left -= 1;
            let mut len = 0usize;
            let mut k = 0;
            loop {
                let b = *self.t.get(k)?;
                len |= usize::from(b & 0x7F) << (7 * k);
                k += 1;
                if b & 0x80 == 0 {
                    break;
                }
            }
            let w = self.t.get(k..k + len)?;
            self.t = &self.t[k + len..];
            Some(w)
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    use super::*;

    /// A device that answers from fixed values, counting its clock.
    struct Dev {
        us: u64,
    }

    impl Sys for Dev {
        fn write(&mut self, _fd: i32, bytes: &[u8]) -> Result<usize, Errno> {
            Ok(bytes.len())
        }
        fn read(&mut self, fd: i32, into: &mut [u8]) -> Result<usize, Errno> {
            if fd == 7 {
                Ok(into.len().min(100))
            } else {
                Err(Errno::BadHandle)
            }
        }
        fn open(&mut self, path: &[u8], _flags: i32) -> Result<i32, Errno> {
            if path == b"/save" {
                Ok(7)
            } else {
                Err(Errno::NoEntry)
            }
        }
        fn close(&mut self, _fd: i32) -> Result<(), Errno> {
            Ok(())
        }
        fn seek(&mut self, _fd: i32, by: i64, _whence: i32) -> Result<i64, Errno> {
            Ok(by)
        }
        fn remove(&mut self, _path: &[u8]) -> Result<(), Errno> {
            Err(Errno::NoEntry)
        }
        fn grow(&mut self, _by: isize) -> Option<usize> {
            None
        }
        fn now_us(&mut self) -> u64 {
            self.us += 1_234;
            self.us
        }
        fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
            Ok(self.us.is_multiple_of(2).then_some(Event {
                kind: 1,
                code: 9,
                down: 1,
                pad: 0,
                x: -3,
                y: 400,
                time_us: self.us - 500,
            }))
        }
        fn snd_played(&mut self) -> Result<u64, Errno> {
            Ok(self.us / 23)
        }
        fn stat(&mut self, _path: &[u8]) -> Result<FileStat, Errno> {
            Ok(FileStat {
                folder: false,
                size: 1 << 40,
                modified: -5,
            })
        }
        fn dir_next(&mut self, _fd: i32, _name: &mut [u8]) -> Result<Option<(usize, bool)>, Errno> {
            Ok(Some((11, true)))
        }
    }

    struct Mem(Vec<u8>, usize);

    impl TapeOut for &mut Mem {
        fn put(&mut self, _sys: &mut dyn Sys, bytes: &[u8]) -> bool {
            if self.0.len() + bytes.len() > self.1 {
                return false;
            }
            self.0.extend_from_slice(bytes);
            true
        }
    }

    /// The same calls a program makes, through any `Sys`; their answers.
    fn play(s: &mut dyn Sys) -> Vec<std::string::String> {
        let mut seen = Vec::new();
        let mut buf = [0u8; 300];
        seen.push(std::format!("{:?}", s.open(b"/save", 0)));
        seen.push(std::format!("{:?}", s.open(b"/nope", 0)));
        for _ in 0..3 {
            seen.push(std::format!("{}", s.now_us()));
            seen.push(std::format!("{:?}", s.input_poll()));
            seen.push(std::format!("{:?}", s.read(7, &mut buf)));
            seen.push(std::format!("{:?}", s.snd_played()));
        }
        seen.push(std::format!("{:?}", s.read(3, &mut buf)));
        seen.push(std::format!("{:?}", s.stat(b"/save")));
        seen.push(std::format!("{:?}", s.dir_next(4, &mut buf)));
        seen.push(std::format!("{:?}", s.remove(b"/x")));
        seen.push(std::format!("{}", s.clock_us()));
        seen
    }

    /// A Sys answered from a tape, for the test (LegacySync's host table
    /// does the same per call).
    struct Back<'t>(Replay<'t>);

    impl Sys for Back<'_> {
        fn write(&mut self, _fd: i32, bytes: &[u8]) -> Result<usize, Errno> {
            Ok(bytes.len())
        }
        fn read(&mut self, _fd: i32, _into: &mut [u8]) -> Result<usize, Errno> {
            self.0.answer(Call::Read).unwrap().map(|n| n as usize)
        }
        fn open(&mut self, _path: &[u8], _flags: i32) -> Result<i32, Errno> {
            self.0.answer(Call::Open).unwrap().map(|n| n as i32)
        }
        fn close(&mut self, _fd: i32) -> Result<(), Errno> {
            self.0.answer(Call::Close).unwrap().map(|_| ())
        }
        fn seek(&mut self, _fd: i32, _by: i64, _whence: i32) -> Result<i64, Errno> {
            self.0.answer(Call::Seek).unwrap().map(|n| n as i64)
        }
        fn remove(&mut self, _path: &[u8]) -> Result<(), Errno> {
            self.0.answer(Call::Done).unwrap().map(|_| ())
        }
        fn grow(&mut self, _by: isize) -> Option<usize> {
            None
        }
        fn now_us(&mut self) -> u64 {
            self.0.time().unwrap()
        }
        fn clock_us(&mut self) -> u64 {
            self.0.time().unwrap()
        }
        fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
            self.0.poll().unwrap()
        }
        fn snd_played(&mut self) -> Result<u64, Errno> {
            self.0.answer(Call::SndPlayed).unwrap()
        }
        fn stat(&mut self, _path: &[u8]) -> Result<FileStat, Errno> {
            self.0.stat().unwrap()
        }
        fn dir_next(&mut self, _fd: i32, _name: &mut [u8]) -> Result<Option<(usize, bool)>, Errno> {
            self.0.dir_next().unwrap()
        }
    }

    #[test]
    fn a_replay_answers_every_call_as_the_device_did() {
        let mut dev = Dev {
            us: 1_000_000_000_000,
        };
        let mut mem = Mem(Vec::new(), usize::MAX);
        let live = {
            let mut t = Taped::new(&mut dev, &mut mem).keeping_files();
            play(&mut t)
        };
        let mut back = Back(Replay::new(&mem.0).unwrap());
        assert_eq!(play(&mut back), live);
        assert!(back.0.done(), "the whole tape read");
        assert_eq!(back.0.left(), None);
        // a few bytes a call: the clock's step, not its value
        assert!(mem.0.len() < 160, "{} bytes", mem.0.len());
    }

    #[test]
    fn the_device_s_tape_keeps_only_what_decides_the_play_and_each_frame() {
        let mut dev = Dev { us: 0 };
        let mut all = Mem(Vec::new(), usize::MAX);
        let mut lean = Mem(Vec::new(), usize::MAX);
        let mut dev2 = Dev { us: 0 };
        {
            let mut t = Taped::new(&mut dev, &mut all).keeping_files();
            play(&mut t);
            t.gfx_frame(&[]).ok();
        }
        {
            let mut t = Taped::new(&mut dev2, &mut lean);
            play(&mut t);
            t.gfx_frame(&[]).ok();
        }
        assert!(lean.0.len() < all.0.len());
        let mut r = Replay::new(&lean.0).unwrap();
        let mut kinds = Vec::new();
        while let Some(rec) = r.next_record() {
            kinds.push(match rec {
                Record::Time(_) => Call::Time,
                Record::Poll(_) => Call::Poll,
                Record::Answer(c, _) => c,
                other => panic!("{other:?} on the device's tape"),
            });
        }
        assert!(r.done());
        assert!(kinds.iter().all(|c| !is_file_call(*c)), "{kinds:?}");
        assert_eq!(kinds.last(), Some(&Call::GfxFrame));
    }

    /// A long tape with every kind of record (a sitting's, in small): the
    /// command line, then many frames of the calls `play` makes.
    fn long_tape() -> Vec<u8> {
        let mut dev = Dev {
            us: 1_000_000_000_000,
        };
        let mut mem = Mem(Vec::new(), usize::MAX);
        {
            let mut t = Taped::new(&mut dev, &mut mem).keeping_files();
            t.args(&[b"xash", b"-rpdemo", b"c1a0e-sitting", b"+map", b"c1a0e"]);
            for _ in 0..200 {
                play(&mut t);
                t.gfx_frame(&[]).ok();
            }
        }
        mem.0
    }

    #[test]
    fn a_streamed_replay_answers_as_the_whole_tape_at_every_window_and_piece() {
        let tape = long_tape();
        let mut whole = Replay::new(&tape).unwrap();
        let words: Vec<Vec<u8>> = whole.args().unwrap().map(<[u8]>::to_vec).collect();
        let mut want = Vec::new();
        while let Some(r) = whole.next_record() {
            want.push(r);
        }
        assert!(whole.done() && want.len() > 3_000, "{}", want.len());
        // windows from the smallest allowed up, pieces from one byte (a
        // refill's every edge) to more than the window
        for window in [MAGIC.len() + RECORD_MAX, 200, 333, 4096] {
            for step in [1, 7, 64, 1000, usize::MAX] {
                let mut buf = std::vec![0u8; window];
                let feed = SliceFeed { rest: &tape, step };
                let mut s = Stream::new(feed, &mut buf).unwrap();
                let got: Vec<Vec<u8>> = s.args().unwrap().map(<[u8]>::to_vec).collect();
                assert_eq!(got, words, "window {window}, step {step}");
                let mut n = 0;
                while let Some(r) = s.next_record() {
                    assert_eq!(
                        Some(&r),
                        want.get(n),
                        "record {n}, window {window}, step {step}"
                    );
                    n += 1;
                }
                assert_eq!(n, want.len(), "window {window}, step {step}");
                assert!(s.done() && s.left().is_none());
            }
        }
    }

    #[test]
    fn a_streamed_replay_stops_where_the_program_leaves_and_names_the_whole_tapes_offset() {
        let tape = long_tape();
        let mut whole = Replay::new(&tape).unwrap();
        let mut buf = std::vec![0u8; 256];
        let mut s = Stream::new(
            SliceFeed {
                rest: &tape,
                step: 50,
            },
            &mut buf,
        )
        .unwrap();
        whole.args().unwrap();
        s.args().unwrap();
        // well past the first window: the same records, then a call the
        // tape doesn't hold
        for _ in 0..1_500 {
            assert_eq!(s.next_record(), whole.next_record());
        }
        assert_eq!(s.answer(Call::SndClose), None);
        assert_eq!(whole.answer(Call::SndClose), None);
        assert_eq!(s.left(), whole.left());
        assert!(s.left().unwrap().at > 256, "the offset in the whole tape");
        assert_eq!(s.time(), None, "every call after it gets nothing");
    }

    #[test]
    fn a_damaged_or_short_tape_streams_safely() {
        let tape = long_tape();
        let mut buf = std::vec![0u8; 512];
        // no header; too small a window
        assert!(
            Stream::new(
                SliceFeed {
                    rest: &tape[1..],
                    step: 9
                },
                &mut buf
            )
            .is_none()
        );
        let mut small = std::vec![0u8; RECORD_MAX];
        assert!(
            Stream::new(
                SliceFeed {
                    rest: &tape,
                    step: 9
                },
                &mut small
            )
            .is_none()
        );
        // cut anywhere: reading never panics and ends
        for cut in [6, 40, 41, 300, 1_000, tape.len() - 1] {
            let mut s = Stream::new(
                SliceFeed {
                    rest: &tape[..cut],
                    step: 13,
                },
                &mut buf,
            )
            .unwrap();
            let _ = s.args();
            let mut n = 0;
            while s.next_record().is_some() {
                n += 1;
                assert!(n < 100_000);
            }
        }
        // garbage after the header: every byte value as a call
        let mut bad = MAGIC.to_vec();
        bad.extend((0..=255u8).cycle().take(5_000));
        let mut s = Stream::new(
            SliceFeed {
                rest: &bad,
                step: 3,
            },
            &mut buf,
        )
        .unwrap();
        let mut n = 0;
        while s.next_any().is_some() {
            n += 1;
            assert!(n < 100_000);
        }
    }

    #[test]
    fn a_program_that_leaves_the_tape_is_stopped_at_the_call_that_differs() {
        let mut dev = Dev { us: 0 };
        let mut mem = Mem(Vec::new(), usize::MAX);
        {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.now_us();
            t.input_poll().unwrap();
        }
        let mut r = Replay::new(&mem.0).unwrap();
        assert!(r.time().is_some());
        // the program asks for the sound's clock where the tape polled
        assert_eq!(r.answer(Call::SndPlayed), None);
        let left = r.left().unwrap();
        assert_eq!((left.made, left.taped), (Call::SndPlayed, Some(Call::Poll)));
        // and every call after it gets nothing
        assert_eq!(r.poll(), None);
        // past the end: the tape's call is none
        let mut r = Replay::new(&mem.0).unwrap();
        r.time().unwrap();
        r.poll().unwrap().unwrap();
        assert_eq!(r.time(), None);
        assert_eq!(r.left().unwrap().taped, None);
    }

    #[test]
    fn a_full_tape_stops_and_the_program_goes_on_untouched() {
        let mut dev = Dev { us: 0 };
        let mut mem = Mem(Vec::new(), 20);
        let mut plain = Dev { us: 0 };
        let want = play(&mut plain);
        let mut t = Taped::new(&mut dev, &mut mem).keeping_files();
        assert_eq!(play(&mut t), want);
        assert!(t.full());
        // what was kept is whole records and replays as far as it goes
        let mut r = Replay::new(&mem.0).unwrap();
        assert_eq!(r.answer(Call::Open), Some(Ok(7)));
    }

    /// A device that keeps what is written to handle 9 (the tape's file)
    /// and counts its closes.
    struct Card {
        dev: Dev,
        file: Vec<u8>,
        closed: u32,
    }

    impl Sys for Card {
        fn write(&mut self, fd: i32, bytes: &[u8]) -> Result<usize, Errno> {
            if fd == 9 {
                self.file.extend_from_slice(bytes);
            }
            Ok(bytes.len())
        }
        fn read(&mut self, fd: i32, into: &mut [u8]) -> Result<usize, Errno> {
            self.dev.read(fd, into)
        }
        fn open(&mut self, path: &[u8], flags: i32) -> Result<i32, Errno> {
            self.dev.open(path, flags)
        }
        fn close(&mut self, fd: i32) -> Result<(), Errno> {
            self.closed += u32::from(fd == 9);
            Ok(())
        }
        fn seek(&mut self, fd: i32, by: i64, whence: i32) -> Result<i64, Errno> {
            self.dev.seek(fd, by, whence)
        }
        fn remove(&mut self, path: &[u8]) -> Result<(), Errno> {
            self.dev.remove(path)
        }
        fn grow(&mut self, _by: isize) -> Option<usize> {
            None
        }
        fn now_us(&mut self) -> u64 {
            self.dev.now_us()
        }
        fn input_poll(&mut self) -> Result<Option<Event>, Errno> {
            self.dev.input_poll()
        }
        fn snd_played(&mut self) -> Result<u64, Errno> {
            self.dev.snd_played()
        }
        fn stat(&mut self, path: &[u8]) -> Result<FileStat, Errno> {
            self.dev.stat(path)
        }
        fn dir_next(&mut self, fd: i32, name: &mut [u8]) -> Result<Option<(usize, bool)>, Errno> {
            self.dev.dir_next(fd, name)
        }
    }

    #[test]
    fn a_tape_file_is_written_through_the_device_s_own_writes_and_closed_at_the_end() {
        let mut card = Card {
            dev: Dev { us: 5 },
            file: Vec::new(),
            closed: 0,
        };
        let mut mem = Mem(Vec::new(), usize::MAX);
        let mut plain = Dev { us: 5 };
        let mut taped_mem = Taped::new(&mut plain, &mut mem);
        for _ in 0..40 {
            play(&mut taped_mem);
        }
        {
            let mut t = Taped::new(&mut card, FileOut::new(9));
            for _ in 0..40 {
                play(&mut t);
            }
            assert!(t.finish());
            assert!(t.full(), "nothing kept after its end");
        }
        assert_eq!(card.closed, 1);
        // the same bytes as the tape kept in memory: whole, in order, more
        // than one 512-byte piece, and none of them taped themselves
        assert!(card.file.len() > 1024);
        assert_eq!(card.file, mem.0);
    }

    #[test]
    fn the_command_line_is_the_tape_s_first_record_and_comes_back_word_by_word() {
        let mut dev = Dev { us: 0 };
        let mut mem = Mem(Vec::new(), usize::MAX);
        let long = [b'x'; 700];
        {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.args(&[b"rp-xash", b"-rpdemo", b"rec-20261208-155835", b"", &long]);
            t.now_us();
        }
        let mut r = Replay::new(&mem.0).unwrap();
        let words: Vec<&[u8]> = r.args().unwrap().collect();
        assert_eq!(
            words,
            [
                &b"rp-xash"[..],
                b"-rpdemo",
                b"rec-20261208-155835",
                b"",
                &long
            ]
        );
        assert_eq!(r.time(), Some(1_234));
        assert!(r.done());
    }

    #[test]
    fn a_tape_is_read_through_record_by_record_whatever_the_calls() {
        // an even clock: the device's polls give events
        let mut dev = Dev { us: 76 };
        let mut mem = Mem(Vec::new(), usize::MAX);
        let n = {
            let mut t = Taped::new(&mut dev, &mut mem);
            t.args(&[b"a", b"-rpdemo", b"b"]);
            for _ in 0..5 {
                play(&mut t);
            }
            t.kept().0
        };
        // the same records with their answers, in order
        let mut r = Replay::new(&mem.0).unwrap();
        let mut times = 0;
        while let Some(rec) = r.next_record() {
            times += u32::from(matches!(rec, Record::Time(_)));
        }
        assert!(r.done());
        assert_eq!(times, 5 * 3 + 5);
        let mut r = Replay::new(&mem.0).unwrap();
        let (mut count, mut events) = (0, 0);
        while let Some((_, e)) = r.next_any() {
            count += 1;
            events += u32::from(e);
        }
        assert!(r.done() && r.left().is_none());
        assert_eq!(count, n);
        assert!(events > 0);
        // a damaged record stops it and says where
        let mut bad = mem.0.clone();
        let at = bad.len() - 3;
        bad.truncate(at);
        bad.push(99);
        let mut r = Replay::new(&bad).unwrap();
        while r.next_any().is_some() {}
        assert!(!r.done());
    }

    #[test]
    fn the_tape_says_what_it_kept_in_the_run_s_log() {
        let mut out = [0u8; 96];
        let n = say(&mut out, 0, 0, true);
        assert_eq!(&out[..n], b"tape: R624: 0 records, 0 bytes, kept\n");
        let n = say(&mut out, u64::MAX, 1_234_567, false);
        assert_eq!(
            &out[..n],
            b"tape: R624: 18446744073709551615 records, 1234567 bytes, cut short\n"
        );
    }

    #[test]
    fn numbers_at_their_edges_come_back() {
        for v in [0i64, 1, -1, 63, -64, 64, i64::MAX, i64::MIN] {
            assert_eq!(unzig(zig(v)), v);
        }
        let mut r = Rec::new(Call::Seek);
        r.result(Ok(u64::MAX));
        let mut rep = Replay {
            t: &r.b[..r.n],
            p: 0,
            last_us: 0,
            left: None,
        };
        assert_eq!(rep.answer(Call::Seek), Some(Ok(u64::MAX)));
        // a damaged tape (a number cut short) is none, never a panic
        let cut = [Call::Seek as u8, 1, 0xFF];
        let mut rep = Replay {
            t: &cut,
            p: 0,
            last_us: 0,
            left: None,
        };
        assert_eq!(rep.answer(Call::Seek), None);
    }
}
