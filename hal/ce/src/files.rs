//! Files an old program opens and reads (ADR-0043 rule 8): those of its own
//! folder, off the list the shell made. What it writes goes to the space set
//! aside on the card, whole pages at a time, and is the file's only once it
//! is closed or flushed ([`Disk`]); where there is no space it is told
//! "access denied", as on a locked card.
//!
//! Rule 0. In Windows Mobile an open goes to the file system's process, a
//! read through its cache and back, and C's own streams buffer once more on
//! top. Here an open is a search in memory; a large read goes from the card
//! into the program's own memory with no copy in between, and what is small
//! or crooked goes through one buffer of 4 KiB a file, made when first
//! needed. `ReadFile` and C's streams are the same file underneath.

use alloc::vec::Vec;
use core::ffi::{c_char, c_int, c_void};

use rp_hal_user::{
    FILE_BLOCK, FILE_MOST, PROGRAM_VA, VIEWS, VIEWS_END, file_read, files_list, sleep, space_read,
    space_write, view_put, view_take,
};

use crate::calls::{free, malloc, room, set_last_error};
use crate::lines::{self, How, Mode};
use crate::maps::{self, Maps, View};
use crate::strings::{Char, len};
use crate::threads::Shared;
use crate::views::{self, Span, Store, Touch, Views};

/// The longest path, and its zero with it (`MAX_PATH`).
pub const LONGEST: usize = 260;

/// What the list says of an entry.
#[derive(Clone, Copy, Debug)]
pub struct About {
    /// Its bytes.
    pub size: u32,
    /// A folder, no file.
    pub folder: bool,
    /// How long the name put in the caller's bytes is.
    pub name: usize,
}

/// A file opened.
#[derive(Clone, Copy, Debug)]
pub struct Opened {
    /// Its entry on the list, for the bytes only the card has.
    pub entry: Option<u32>,
    /// Its number among those open to be written (`None`: only read, as the
    /// card has it).
    pub work: Option<u32>,
    /// Its size.
    pub size: u32,
    /// It was there before.
    pub existed: bool,
}

/// Where a page of a file is.
#[derive(Clone, Copy, Debug)]
pub enum Where {
    /// In the space from this unit on, so many units.
    Space(u32, u32),
    /// On the card as it was: so many bytes from the page on; less than a
    /// page: zeros after them.
    Card(u32),
    /// Nowhere: zeros.
    Zeros,
}

/// A change of the files, all or nothing.
#[derive(Clone, Copy, Debug)]
pub enum Change<'a> {
    /// The file at the path is taken away.
    Delete(&'a [u8]),
    /// The folder is made.
    Folder(&'a [u8]),
    /// The file at the first path is at the second.
    Rename(&'a [u8], &'a [u8]),
    /// What the open file is made of is what it is.
    Keep(u32),
}

/// What answers for the files: the program above this crate
/// ([`crate::files!`]). Errors are Windows' numbers.
#[allow(clippy::missing_errors_doc, reason = "said above, once")]
pub trait Disk: Sync {
    /// The entry at a path.
    fn find(&self, path: &[u8]) -> Option<u32>;
    /// The first entry from `from` on that a search asks for.
    fn next(&self, search: &[u8], from: u32) -> Option<u32>;
    /// What entry `k` is, its last name put in `name`.
    fn about(&self, k: u32, name: &mut [u8; LONGEST]) -> Option<About>;
    /// The program's own path, and how long (0: it has none).
    fn own_path(&self, path: &mut [u8; LONGEST]) -> usize;
    /// Opens the file at a path.
    fn open(&self, path: &[u8], how: How) -> Result<Opened, u32>;
    /// Where the open file's page is.
    fn page(&self, work: u32, page: u32) -> Where;
    /// Units to write pages `page` on into, `n` at most, whole, now: the
    /// first and how many. The file is `size` long after if they reach that.
    fn write(&self, work: u32, page: u32, n: u32, size: u32) -> Result<(u32, u32), u32>;
    /// The open file is `size` long from now on.
    fn resize(&self, work: u32, size: u32) -> Result<(), u32>;
    /// Closes it; what wasn't kept is lost.
    fn close(&self, work: u32);
    /// On the card when it returns. False: a rename whose file must have its
    /// pages written first.
    fn change(&self, what: Change<'_>) -> Result<bool, u32>;
}

unsafe extern "Rust" {
    /// [`crate::files!`]'s, defined by the program.
    safe fn rp_ce_disk() -> &'static dyn Disk;
}

fn disk() -> &'static dyn Disk {
    rp_ce_disk()
}

const NOT_FOUND: u32 = 2;
const NO_PATH: u32 = 3;
const DENIED: u32 = 5;
const BAD_HANDLE: u32 = 6;
const NO_ROOM: u32 = 8;
const NO_MORE: u32 = 18;
const WRITE_FAULT: u32 = 29;
const READ_FAULT: u32 = 30;
const BAD_PARAMETER: u32 = 87;
const DISK_FULL: u32 = 112;
const EXISTED: u32 = 183;
const BEFORE_START: u32 = 131;

/// -1: no handle, no attributes, no place.
const NONE: u32 = !0;

const ATTRIBUTE_FOLDER: u32 = 0x10;
const ATTRIBUTE_FILE: u32 = 0x20;

// ---- the list -------------------------------------------------------------

/// The list's words in the heap: where, and how many.
static LIST: Shared<(usize, usize)> = Shared::new((0, 0));

/// Brings the list the kernel holds into the program's memory, once, before
/// the program starts; whether there is one.
#[must_use]
#[optimize(size)]
pub fn take_list() -> bool {
    let mut head = [0; 4];
    if files_list(0, &mut head) != head.len() {
        return false;
    }
    let n = head[2] as usize;
    let to = n
        .checked_mul(4)
        .map_or(core::ptr::null_mut(), |n| malloc(n));
    if to.is_null() || n < head.len() {
        return false;
    }
    // SAFETY: a block of `n` words just made, aligned to 8, no one else's;
    // written whole before any word is read.
    let words = unsafe {
        core::ptr::write_bytes(to.cast::<u32>(), 0, n);
        core::slice::from_raw_parts_mut(to.cast::<u32>(), n)
    };
    let mut at = 0;
    for part in words.chunks_mut(FILE_MOST as usize / 4) {
        if files_list(at, part) != part.len() {
            free(to);
            return false;
        }
        at += part.len() as u32;
    }
    LIST.with(|l| *l = (to as usize, n));
    true
}

/// Word `i` of the list.
#[must_use]
pub fn list_word(i: usize) -> Option<u32> {
    let (at, n) = LIST.with(|l| *l);
    // SAFETY: inside the block `take_list` filled, kept for good.
    (i < n).then(|| unsafe { ((at as *const u32).add(i)).read() })
}

// ---- open files -----------------------------------------------------------

/// A unit of the space, too (`rp_kernel_gamemode::space`).
const BUFFER: u32 = 4096;
/// The card's blocks in it.
const SECTORS: u32 = BUFFER / FILE_BLOCK;
const _: () = assert!(BUFFER.is_multiple_of(FILE_BLOCK) && BUFFER <= FILE_MOST);

/// One open file. The buffer holds the bytes from `held`, a whole number of
/// [`BUFFER`]s.
#[derive(Clone, Copy)]
struct Open {
    entry: u32,
    size: u32,
    at: u32,
    buffer: usize,
    held: u32,
    /// C's text mode.
    text: bool,
    /// C's end mark: a read met the end.
    end: bool,
    /// Its number among the open ones ([`Opened::work`]), or [`NONE`].
    work: u32,
    write: bool,
    /// Every write goes to the end (C's `a`).
    append: bool,
    /// The buffer has what the space hasn't.
    owed: bool,
    /// Something of it couldn't be written: it stays as it was last kept.
    broken: bool,
}

impl Open {
    #[optimize(size)]
    fn new(entry: u32, size: u32, text: bool) -> Self {
        Self {
            entry,
            size,
            at: 0,
            buffer: 0,
            held: NONE,
            text,
            end: false,
            work: NONE,
            write: false,
            append: false,
            owed: false,
            broken: false,
        }
    }

    #[optimize(size)]
    fn opened(o: Opened, mode: Mode) -> Self {
        Self {
            work: o.work.unwrap_or(NONE),
            write: mode.how.write,
            append: mode.append,
            ..Self::new(o.entry.unwrap_or(NONE), o.size, mode.text)
        }
    }

    /// The page at `from` from where it is into the buffer.
    #[optimize(size)]
    fn load(&mut self, from: u32) -> bool {
        let to = self.buffer as *mut u8;
        let place = if self.work == NONE {
            Where::Card(BUFFER)
        } else {
            disk().page(self.work, from / BUFFER)
        };
        let has = match place {
            Where::Space(unit, _) => {
                // SAFETY: `to` is a block of `BUFFER` bytes, this open
                // file's own, of plain numbers.
                return unsafe { space_read(unit * SECTORS, to as u32, BUFFER) };
            }
            Where::Card(n) => {
                // SAFETY: as above.
                let got = unsafe { file_read(self.entry, from, to as u32, BUFFER) };
                if got.is_none() {
                    return false;
                }
                n.min(BUFFER)
            }
            Where::Zeros => 0,
        };
        // SAFETY: the same block's rest: `has` is `BUFFER` at most.
        unsafe { to.add(has as usize).write_bytes(0, (BUFFER - has) as usize) };
        true
    }

    /// The buffer brought to the page at `from`.
    #[optimize(size)]
    fn bring(&mut self, from: u32) -> Result<(), u32> {
        if self.held == from {
            return Ok(());
        }
        self.flush()?;
        if self.buffer == 0 {
            let new = malloc(BUFFER as usize);
            if new.is_null() {
                return Err(NO_ROOM);
            }
            self.buffer = new as usize;
        }
        self.held = NONE;
        if !self.load(from) {
            return Err(READ_FAULT);
        }
        self.held = from;
        Ok(())
    }

    /// Pages `page` on, `n` of them at most, from `from`; how many bytes. The
    /// file is `size` long with them.
    #[optimize(size)]
    fn pages_out(&mut self, page: u32, n: u32, size: u32, from: u32) -> Result<u32, u32> {
        let r = disk().write(self.work, page, n, size);
        let r = r.and_then(|(unit, n)| {
            let done = space_write(unit * SECTORS, from, n * BUFFER);
            done.then_some(n * BUFFER).ok_or(WRITE_FAULT)
        });
        self.broken |= r.is_err();
        r
    }

    /// What the buffer has and the space hasn't, there.
    #[optimize(size)]
    fn flush(&mut self) -> Result<(), u32> {
        if self.owed {
            self.pages_out(self.held / BUFFER, 1, self.size, self.buffer as u32)?;
            self.owed = false;
        }
        Ok(())
    }

    /// What it is now is what it is, on the card.
    #[optimize(size)]
    fn keep(&mut self) -> Result<(), u32> {
        if !self.write {
            return Ok(());
        }
        self.flush()?;
        if self.broken {
            return Err(WRITE_FAULT);
        }
        disk().change(Change::Keep(self.work)).map(|_| ())
    }

    /// `n` bytes at `from` written where it is.
    ///
    /// # Safety
    /// `from` is `n` bytes of the program's.
    #[optimize(size)]
    unsafe fn write(&mut self, from: *const u8, n: u32) -> Result<(), u32> {
        if !paged(from as u32) {
            // SAFETY: the caller's.
            return unsafe { self.write_from(from, n) };
        }
        through(from as u32, n, false, |memory, n| {
            // SAFETY: a piece this thread holds.
            unsafe { self.write_from(memory as *const u8, n) }.map(|()| n)
        })
        .map(|_| ())
    }

    /// The same, from memory that is there.
    ///
    /// # Safety
    /// As [`Self::write`].
    #[optimize(size)]
    unsafe fn write_from(&mut self, from: *const u8, n: u32) -> Result<(), u32> {
        if !self.write {
            return Err(DENIED);
        }
        if self.append {
            self.at = self.size;
        }
        // (a place of its own past the end: so the last isn't `NONE`)
        if self.at.checked_add(n).is_none_or(|end| end > NONE - BUFFER) {
            return Err(DISK_FULL);
        }
        let mut done = 0;
        while done < n {
            let from = from.wrapping_add(done as usize);
            let (left, into) = (n - done, self.at % BUFFER);
            let whole = (left - left % BUFFER).min(FILE_MOST);
            let put = if into == 0 && whole > 0 && (from as usize).is_multiple_of(4) {
                self.flush()?;
                self.held = NONE;
                self.pages_out(
                    self.at / BUFFER,
                    whole / BUFFER,
                    self.at + whole,
                    from as u32,
                )?
            } else {
                self.bring(self.at - into)?;
                let put = left.min(BUFFER - into);
                // SAFETY: the caller's bytes to the buffer's own.
                unsafe {
                    let to = (self.buffer as *mut u8).add(into as usize);
                    core::ptr::copy_nonoverlapping(from, to, put as usize);
                }
                self.owed = true;
                put
            };
            done += put;
            self.at += put;
            self.size = self.size.max(self.at);
        }
        Ok(())
    }

    /// It ends where it is.
    #[optimize(size)]
    fn end_here(&mut self) -> Result<(), u32> {
        if !self.write {
            return Err(DENIED);
        }
        let into = self.at % BUFFER;
        if self.at < self.size {
            if into != 0 {
                // (so that what was cut off isn't back if it grows again)
                self.bring(self.at - into)?;
                // SAFETY: the rest of the buffer.
                unsafe {
                    let to = (self.buffer as *mut u8).add(into as usize);
                    to.write_bytes(0, (BUFFER - into) as usize);
                }
                self.owed = true;
            } else if self.held != NONE && self.held >= self.at {
                (self.held, self.owed) = (NONE, false);
            }
        }
        disk().resize(self.work, self.at)?;
        self.size = self.at;
        Ok(())
    }

    /// C's character written.
    #[optimize(size)]
    fn put(&mut self, b: u8) -> Result<(), u32> {
        let both = [b'\r', b];
        let out = if self.text && b == b'\n' {
            &both[..]
        } else {
            &both[1..]
        };
        // SAFETY: bytes of ours.
        unsafe { self.write(out.as_ptr(), out.len() as u32) }
    }

    /// The buffer brought to where the file's byte `at` is; that byte's
    /// address, and how many of the file's follow it there.
    fn buffered(&mut self, at: u32) -> Result<(*const u8, u32), u32> {
        let left = self.size.checked_sub(at).filter(|&n| n > 0);
        let left = left.ok_or(READ_FAULT)?;
        let from = at - at % BUFFER;
        self.bring(from)?;
        let into = at - from;
        let p = (self.buffer as *const u8).wrapping_add(into as usize);
        Ok((p, left.min(BUFFER - into)))
    }

    /// The next `n` bytes, as many as there are, to `to`; how many.
    ///
    /// # Safety
    /// `to` is `n` bytes of the program's.
    unsafe fn read(&mut self, to: *mut u8, n: u32) -> Result<u32, u32> {
        if !paged(to as u32) {
            // SAFETY: the caller's.
            return unsafe { self.read_to(to, n) };
        }
        through(to as u32, n, true, |memory, n| {
            // SAFETY: a piece this thread holds.
            unsafe { self.read_to(memory as *mut u8, n) }
        })
    }

    /// Whether nothing was ever written to `from..from + n`: all zeros.
    #[optimize(size)]
    fn blank(&self, from: u32, n: u32) -> bool {
        let page = |at| at / BUFFER;
        self.work != NONE
            && !(self.owed && self.held.wrapping_sub(from) < n)
            && (page(from)..=page(from + n - 1))
                .all(|p| matches!(disk().page(self.work, p), Where::Zeros))
    }

    /// The same, to memory that is there.
    ///
    /// # Safety
    /// As [`Self::read`].
    unsafe fn read_to(&mut self, to: *mut u8, n: u32) -> Result<u32, u32> {
        let all = n.min(self.size.saturating_sub(self.at));
        let mut done = 0;
        while done < all {
            let to = to.wrapping_add(done as usize);
            let left = all - done;
            let whole = (left - left % FILE_BLOCK).min(FILE_MOST);
            let straight = self.at.is_multiple_of(FILE_BLOCK) && (to as usize).is_multiple_of(4);
            let there = if straight && whole >= BUFFER {
                self.straight(whole)?
            } else {
                Where::Zeros
            };
            let got = match there {
                // SAFETY: the caller's, `n` of its bytes.
                Where::Space(unit, n) => unsafe { space_read(unit * SECTORS, to as u32, n) }
                    .then_some(n)
                    .ok_or(READ_FAULT)?,
                // SAFETY: as above.
                Where::Card(n) => unsafe { file_read(self.entry, self.at, to as u32, n) }
                    .filter(|&got| got == n)
                    .ok_or(READ_FAULT)?,
                Where::Zeros => {
                    let (from, there) = self.buffered(self.at)?;
                    // (crooked: only up to where the straight part starts)
                    let got = left.min(there);
                    // SAFETY: the buffer's own bytes to the caller's.
                    unsafe { core::ptr::copy_nonoverlapping(from, to, got as usize) };
                    got
                }
            };
            done += got;
            self.at += got;
        }
        Ok(done)
    }

    /// Where the next bytes are if they can go straight to the program,
    /// `whole` of them at most: how many (for `Space` too: bytes).
    #[optimize(size)]
    fn straight(&mut self, whole: u32) -> Result<Where, u32> {
        if self.work == NONE {
            return Ok(Where::Card(whole));
        }
        self.flush()?;
        if !self.at.is_multiple_of(BUFFER) {
            return Ok(Where::Zeros);
        }
        let whole = whole - whole % BUFFER;
        Ok(match disk().page(self.work, self.at / BUFFER) {
            Where::Space(unit, n) => Where::Space(unit, whole.min(n.saturating_mul(BUFFER))),
            Where::Card(n) if n >= BUFFER => Where::Card(whole.min(n - n % BUFFER)),
            _ => Where::Zeros,
        })
    }

    /// C's next character.
    fn character(&mut self) -> Option<u8> {
        let (mut failed, at) = (false, self.at);
        let got = lines::next(self.text, |k| {
            let at = at.checked_add(k).filter(|&at| at < self.size)?;
            match self.buffered(at) {
                // SAFETY: a byte of the buffer.
                Ok((p, _)) => Some(unsafe { p.read() }),
                Err(e) => {
                    set_last_error(e);
                    failed = true;
                    None
                }
            }
        });
        match got {
            Some((b, n)) => {
                self.at += n;
                Some(b)
            }
            None => {
                self.end = !failed;
                None
            }
        }
    }

    /// Whether all it was given is on the card.
    #[optimize(size)]
    fn close(mut self) -> Result<(), u32> {
        let kept = self.keep();
        if self.work != NONE {
            disk().close(self.work);
        }
        free(self.buffer as *mut c_void);
        kept
    }
}

/// A search (`FindFirstFile`): its path, a block of the heap's, and where it
/// goes on.
#[derive(Clone, Copy)]
struct Search {
    path: usize,
    len: usize,
    from: u32,
}

#[derive(Clone, Copy)]
enum What {
    Free,
    /// A thread is reading it.
    Busy,
    File(Open),
    Search(Search),
}

/// The most open at a time: a guard against a program that never closes
/// one, no more. A place is taken from the heap when it is first needed.
const OPENS: usize = 1 << 10;

struct Slot {
    what: What,
    /// Counted up each time it is given out, so an old handle is caught.
    turn: u8,
}

static OPEN: Shared<Vec<Slot>> = Shared::new(Vec::new());

/// Handles here, beside `threads`' own.
const HANDLES: u32 = 0x4100_0000;

#[optimize(size)]
fn handle(k: usize, turn: u8) -> u32 {
    HANDLES | u32::from(turn) << 14 | (k as u32) << 2
}

/// A handle for `what`; `None`: too many are open.
#[optimize(size)]
fn keep(what: What) -> Option<u32> {
    let h = OPEN.with(|all| {
        if let Some(k) = all.iter().position(|s| matches!(s.what, What::Free)) {
            let turn = all[k].turn.wrapping_add(1);
            all[k] = Slot { what, turn };
            return Some(handle(k, turn));
        }
        let k = all.len();
        if k >= OPENS || all.try_reserve(1).is_err() {
            return None;
        }
        all.push(Slot { what, turn: 1 });
        Some(handle(k, 1))
    });
    if h.is_none() {
        set_last_error(NO_ROOM);
    }
    h
}

/// `h`'s slot emptied for this thread, waiting while another reads: a read
/// of the card is far too long to hold the lock over.
#[inline(never)]
#[optimize(size)]
fn borrow(h: u32) -> Option<(usize, What)> {
    let k = (h >> 2 & 0xFFF) as usize;
    loop {
        let what = OPEN.with(|all| {
            let s = all.get_mut(k).filter(|s| h == handle(k, s.turn))?;
            match s.what {
                What::Free => None,
                What::Busy => Some(What::Busy),
                what => {
                    s.what = What::Busy;
                    Some(what)
                }
            }
        });
        match what {
            Some(What::Busy) => {
                let _ = sleep(crate::calls::HZ / 5_000);
            }
            Some(what) => return Some((k, what)),
            None => {
                set_last_error(BAD_HANDLE);
                return None;
            }
        }
    }
}

#[inline(never)]
#[optimize(size)]
fn put_back(k: usize, what: What) {
    OPEN.with(|all| all[k].what = what);
}

/// `f` on the open file `h`; `None`, and the error set, if it is none.
#[optimize(size)]
fn file<R>(h: u32, f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    let (k, mut what) = borrow(h)?;
    let r = match &mut what {
        What::File(o) => Some(f(o)),
        _ => None,
    };
    put_back(k, what);
    if r.is_none() {
        set_last_error(BAD_HANDLE);
    }
    r
}

/// Closes `h` if it is one of these; `None`: it is none of this module's.
#[optimize(size)]
pub fn close(h: u32) -> Option<bool> {
    if Maps::mine(h) {
        let r = MAPS.with(|t| t.close(h));
        return Some(told(Some(r.map(ended))) != 0);
    }
    if h & 0xFFFF_0000 == STANDARD {
        return Some(true);
    }
    if h & 0xFF00_0000 != HANDLES {
        return None;
    }
    if MAPS.with(|t| t.holds(h)) {
        return Some(true);
    }
    let Some((k, what)) = borrow(h) else {
        return Some(false);
    };
    put_back(k, What::Free);
    match what {
        What::File(o) => {
            if let Err(e) = o.close() {
                set_last_error(e);
                return Some(false);
            }
        }
        What::Search(s) => free(s.path as *mut c_void),
        What::Free | What::Busy => {}
    }
    Some(true)
}

/// `f` on every open file.
#[optimize(size)]
fn every(mut f: impl FnMut(u32)) {
    let mut k = 0;
    while let Some(h) = OPEN.with(|all| {
        let s = all.get(k)?;
        let is = !matches!(s.what, What::Free | What::Search(_));
        Some(is.then(|| handle(k, s.turn)))
    }) {
        if let Some(h) = h {
            f(h);
        }
        k += 1;
    }
}

/// What the runner closes as the program ends ([`at_exit`]).
static LAST: Shared<Option<fn()>> = Shared::new(None);

/// `f` once, however the program ends: by its first thread's end, by
/// `ExitThread`, or by `TerminateProcess`, which is how every program made
/// with Microsoft's tools does. (Asked only of the runner's own two ways
/// out, that one went past it until 2026-12-30: no recording was ever
/// closed, nor the sound and the 2700G given back.)
pub fn at_exit(f: fn()) {
    LAST.with(|l| *l = Some(f));
}

/// The program's end: what the runner has open closed ([`at_exit`]), its
/// files too, as Windows does for it, then `code`.
#[optimize(size)]
pub fn exit(code: u32) -> ! {
    if let Some(f) = LAST.with(Option::take) {
        f();
    }
    SPEECH.with(Speech::end);
    if crate::trace::TRACING {
        crate::trace::told(code);
    }
    let mut n = 0;
    while let Some(at) = MAPS.with(|t| t.nth(n)) {
        n += 1;
        let (owed, kept) = if paged(at as u32) {
            long(|all, _| all.owes(at as u32))
        } else {
            (0, true)
        };
        match MAPS.with(|t| t.at(at)) {
            Some(v) if !kept && owed > SCRATCH => dropped(at, v),
            _ => _ = unmap_view(at),
        }
    }
    every(|h| {
        let _ = close(h);
    });
    rp_hal_user::exit(code)
}

/// The path at `s` as the list has names; `None` for a null one, or one too
/// long to be there.
///
/// # Safety
/// `s` is null or a string of the program's.
#[inline(never)]
#[optimize(size)]
unsafe fn text<T: Char>(s: *const T, out: &mut [u8; LONGEST]) -> Option<usize> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the caller's string.
    let n = unsafe { len(s) };
    if n >= LONGEST {
        return None;
    }
    let mut end = 0;
    // SAFETY: inside the string. (A narrow one's bytes are Latin-1.)
    let units = (0..n).map(|i| unsafe { s.add(i).read() }.code() as u16);
    for c in char::decode_utf16(units) {
        let c = c.ok()?;
        c.encode_utf8(out.get_mut(end..end + c.len_utf8())?);
        end += c.len_utf8();
    }
    Some(end)
}

/// `f` with the path at `s` ([`text`]).
///
/// # Safety
/// As [`text`].
#[optimize(size)]
unsafe fn path<T: Char, R>(s: *const T, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    let mut out = [0; LONGEST];
    // SAFETY: the caller's.
    let end = unsafe { text(s, &mut out) }?;
    Some(f(&out[..end]))
}

/// `name` as the program's kind of letters into `to`, `room` of them its
/// zero included, `/` as `\`; how many.
///
/// # Safety
/// `to` is `room` letters of the program's.
#[optimize(size)]
unsafe fn letters(name: &[u8], to: *mut u16, room: usize) -> usize {
    let Some(last) = room.checked_sub(1) else {
        return 0;
    };
    let name = core::str::from_utf8(name).unwrap_or("?");
    let mut n = 0;
    for c in name.encode_utf16().take(last) {
        let c = if c == u16::from(b'/') {
            u16::from(b'\\')
        } else {
            c
        };
        // SAFETY: before the last of the caller's letters.
        unsafe { to.add(n).write_unaligned(c) };
        n += 1;
    }
    // SAFETY: at most the last.
    unsafe { to.add(n).write_unaligned(0) };
    n
}

/// The entry at `s` and what it is; the error set if there is none.
///
/// # Safety
/// As `path`.
#[optimize(size)]
unsafe fn entry<T: Char>(s: *const T) -> Option<(u32, About)> {
    let mut name = [0; LONGEST];
    // SAFETY: the caller's.
    let found = unsafe { path(s, |p| disk().find(p)) }
        .flatten()
        .and_then(|k| Some((k, disk().about(k, &mut name)?)));
    if found.is_none() {
        set_last_error(NOT_FOUND);
    }
    found
}

// ---- Windows' functions ---------------------------------------------------

/// The file at `name` opened: its handle, and whether it was there; the
/// error set if not.
///
/// # Safety
/// As `path`.
#[optimize(size)]
unsafe fn open<T: Char>(name: *const T, mode: Mode) -> Option<(u32, bool)> {
    // (a program with no console sends what it says to files of these names
    // at the device's root: SDL's do. It is the run log's here.)
    let spoken = |p: &[u8]| match p {
        [b'\\' | b'/', p @ ..] if p.eq_ignore_ascii_case(b"stdout.txt") => 1,
        [b'\\' | b'/', p @ ..] if p.eq_ignore_ascii_case(b"stderr.txt") => 2,
        _ => 0,
    };
    // SAFETY: the caller's.
    if mode.how.write
        && let Some(which @ 1..) = unsafe { path(name, spoken) }
    {
        return Some((STANDARD + which, false));
    }
    // SAFETY: the caller's.
    let r = unsafe { path(name, |p| disk().open(p, mode.how)) };
    match r.unwrap_or(Err(NO_PATH)) {
        Ok(o) => {
            let h = keep(What::File(Open::opened(o, mode)));
            if h.is_none()
                && let Some(work) = o.work
            {
                disk().close(work);
            }
            Some((h?, o.existed))
        }
        Err(e) => {
            set_last_error(e);
            None
        }
    }
}

#[optimize(size)]
pub unsafe extern "C" fn create_file(
    name: *const u16,
    access: u32,
    _share: u32,
    _security: u32,
    how: u32,
    _flags: u32,
    _template: u32,
) -> u32 {
    const WRITE: u32 = 0x4000_0000;
    // (new, always, existing, open always, emptied)
    let (make, only_new, empty) = match how {
        1 => (true, true, false),
        2 => (true, false, true),
        3 => (false, false, false),
        4 => (true, false, false),
        5 => (false, false, true),
        _ => {
            set_last_error(BAD_PARAMETER);
            return NONE;
        }
    };
    let how = How {
        write: access & WRITE != 0,
        make,
        only_new,
        empty,
    };
    let mode = Mode {
        how,
        text: false,
        append: false,
    };
    // SAFETY: the program's string.
    let Some((h, existed)) = (unsafe { open(name, mode) }) else {
        return NONE;
    };
    set_last_error(if make && existed { EXISTED } else { 0 });
    h
}

/// The outcome as Windows' functions say it, the error set.
#[optimize(size)]
fn told(r: Option<Result<(), u32>>) -> c_int {
    match r {
        Some(Ok(())) => return 1,
        Some(Err(e)) => set_last_error(e),
        None => {}
    }
    0
}

/// # Safety
/// As `path`.
#[optimize(size)]
unsafe fn change(name: *const u16, what: impl FnOnce(&[u8]) -> Result<(), u32>) -> c_int {
    // SAFETY: the caller's.
    told(Some(unsafe { path(name, what) }.unwrap_or(Err(NO_PATH))))
}

#[optimize(size)]
pub unsafe extern "C" fn delete_file(name: *const u16) -> c_int {
    // SAFETY: the program's string.
    unsafe { change(name, |p| disk().change(Change::Delete(p)).map(|_| ())) }
}

#[optimize(size)]
pub unsafe extern "C" fn create_directory(name: *const u16, _security: u32) -> c_int {
    // SAFETY: the program's string.
    unsafe { change(name, |p| disk().change(Change::Folder(p)).map(|_| ())) }
}

/// Every page of the file at `p` that only the card has, into the space.
#[inline(never)]
#[optimize(size)]
fn take_in(p: &[u8]) -> Result<(), u32> {
    let mode = Mode {
        how: How {
            write: true,
            make: false,
            only_new: false,
            empty: false,
        },
        text: false,
        append: false,
    };
    let mut o = Open::opened(disk().open(p, mode.how)?, mode);
    let mut from = 0;
    let mut r = Ok(());
    while from < o.size && r.is_ok() {
        if matches!(disk().page(o.work, from / BUFFER), Where::Card(_)) {
            r = o.bring(from);
            o.owed = r.is_ok();
        }
        from += BUFFER;
    }
    o.broken |= r.is_err();
    let kept = o.close();
    r.and(kept)
}

#[optimize(size)]
pub unsafe extern "C" fn move_file(from: *const u16, to: *const u16) -> c_int {
    let both = |from: &[u8], to: &[u8]| {
        let what = Change::Rename(from, to);
        if disk().change(what)? {
            return Ok(());
        }
        take_in(from)?;
        disk().change(what)?.then_some(()).ok_or(WRITE_FAULT)
    };
    let to = |a: &[u8]| {
        // SAFETY: the program's string.
        unsafe { path(to, |b| both(a, b)) }.unwrap_or(Err(NO_PATH))
    };
    // SAFETY: the program's string.
    unsafe { change(from, to) }
}

#[optimize(size)]
pub extern "C" fn set_end_of_file(h: u32) -> c_int {
    told(file(h, Open::end_here))
}

#[optimize(size)]
pub extern "C" fn flush_file(h: u32) -> c_int {
    told(file(h, Open::keep))
}

#[optimize(size)]
pub unsafe extern "C" fn read_file(
    h: u32,
    to: *mut u8,
    n: u32,
    got: *mut u32,
    _overlapped: u32,
) -> c_int {
    // SAFETY: the program's own memory (the crate's docs).
    let read = file(h, |o| unsafe { o.read(to, n) });
    let (done, ok) = match read {
        Some(Ok(done)) => (done, true),
        Some(Err(e)) => {
            set_last_error(e);
            (0, false)
        }
        None => (0, false),
    };
    if !got.is_null() {
        // SAFETY: as above.
        unsafe { got.write_unaligned(done) };
    }
    c_int::from(ok)
}

#[optimize(size)]
pub unsafe extern "C" fn write_file(
    h: u32,
    from: *const u8,
    n: u32,
    done: *mut u32,
    _overlapped: u32,
) -> c_int {
    let ok = if speaks(h) {
        // SAFETY: the program's own memory.
        unsafe { say(from, n) };
        1
    } else {
        // SAFETY: as above.
        told(file(h, |o| unsafe { o.write(from, n) }))
    };
    if !done.is_null() {
        // SAFETY: the program's own word.
        unsafe { done.write_unaligned(if ok != 0 { n } else { 0 }) };
    }
    ok
}

/// `from`: 0 the start, 1 where it is, 2 the end.
#[optimize(size)]
fn seek(o: &mut Open, by: i64, from: u32) -> Result<u32, u32> {
    let base = match from {
        0 => 0,
        1 => o.at,
        2 => o.size,
        _ => return Err(BAD_PARAMETER),
    };
    o.at = lines::moved(base, by).ok_or(if by < 0 { BEFORE_START } else { BAD_PARAMETER })?;
    o.end = false;
    Ok(o.at)
}

#[optimize(size)]
pub unsafe extern "C" fn set_file_pointer(h: u32, low: i32, high: *mut i32, from: u32) -> u32 {
    let by = if high.is_null() {
        i64::from(low)
    } else {
        // SAFETY: the program's own word.
        i64::from(unsafe { high.read_unaligned() }) << 32 | i64::from(low as u32)
    };
    match file(h, |o| seek(o, by, from)) {
        Some(Ok(at)) => {
            if !high.is_null() {
                // SAFETY: as above.
                unsafe { high.write_unaligned(0) };
            }
            // (-1 may be a place too: told apart by this)
            set_last_error(0);
            at
        }
        Some(Err(e)) => {
            set_last_error(e);
            NONE
        }
        None => NONE,
    }
}

#[optimize(size)]
pub unsafe extern "C" fn file_size(h: u32, high: *mut u32) -> u32 {
    let size = file(h, |o| o.size);
    if size.is_some() {
        set_last_error(0);
        if !high.is_null() {
            // SAFETY: the program's own word.
            unsafe { high.write_unaligned(0) };
        }
    }
    size.unwrap_or(NONE)
}

/// The files opened as memory.
static MAPS: Shared<Maps> = Shared::new(Maps::new());

/// A mapping nothing uses any more: its file closed, or its memory given
/// back.
#[optimize(size)]
fn ended(m: Option<maps::Map>) {
    if let Some(m) = m {
        if m.file == maps::NO_FILE {
            free(m.base as *mut c_void);
        } else {
            let _ = close(m.file);
        }
    }
}

/// `CreateFileMapping`: of the file `h`, which is the mapping's from now on
/// (closed too if there is none), or of memory alone. No name is looked for:
/// one program runs at a time, so none has it.
#[optimize(size)]
pub extern "C" fn create_mapping(
    h: u32,
    _security: u32,
    rights: u32,
    high: u32,
    low: u32,
    _name: u32,
) -> u32 {
    /// `PAGE_READWRITE`.
    const WRITE: u32 = 4;
    let write = rights & 0xFF == WRITE;
    let made = || {
        if high != 0 {
            return Err(maps::NO_ROOM);
        }
        if h == NONE {
            if low == 0 {
                return Err(BAD_PARAMETER);
            }
            let base = malloc(low as usize);
            if base.is_null() {
                return Err(maps::NO_ROOM);
            }
            // SAFETY: the block just taken, so long.
            unsafe { base.write_bytes(0, low as usize) };
            let r = MAPS.with(|t| t.add(maps::NO_FILE, base as usize, low, true));
            if r.is_err() {
                free(base);
            }
            return r;
        }
        let size = file(h, |o| {
            if low > o.size {
                if !write {
                    return Err(maps::NO_ROOM);
                }
                // The file is made as long as its memory, as Windows does.
                let was = core::mem::replace(&mut o.at, low);
                let r = o.end_here();
                o.at = was;
                r?;
            }
            Ok(if low == 0 { o.size } else { low })
        })
        .unwrap_or(Err(BAD_HANDLE))?;
        if size == 0 {
            /// `ERROR_FILE_INVALID`.
            const EMPTY: u32 = 1006;
            return Err(EMPTY);
        }
        MAPS.with(|t| t.add(h, 0, size, write))
    };
    match made() {
        Ok(m) => {
            set_last_error(0);
            m
        }
        Err(e) => {
            if h != NONE {
                let _ = close(h);
            }
            set_last_error(e);
            0
        }
    }
}

/// A view this long or longer is brought in piece by piece; a shorter one
/// is one read.
const LONG: u32 = 1 << 20;
/// What a view nothing was ever read from may owe its file when the program
/// just ends: more is the program's scratch, and the card is spared it.
const SCRATCH: u32 = 8 << 20;

/// The heap's blocks the pieces are in.
struct Blocks {
    all: Vec<usize>,
    next: u32,
    left: u32,
}

/// The long views, and the blocks. Held while the card is read: a thread
/// that touches another piece then waits its turn for the card anyway.
static LONG_VIEWS: Shared<(Views, Blocks)> = Shared::new((
    Views::new((VIEWS, VIEWS_END)),
    Blocks {
        all: Vec::new(),
        next: 0,
        left: 0,
    },
));

/// Whether `at` is where long views are.
pub(crate) const fn paged(at: u32) -> bool {
    at >= VIEWS && at < VIEWS_END
}

/// `f` on the long views and what they are kept with.
fn long<R>(f: impl FnOnce(&mut Views, &mut Blocks) -> R) -> R {
    let mut held = LONG_VIEWS.take();
    let (v, b) = &mut *held;
    f(v, b)
}

/// The program touched `at`, and it wasn't there or not to be written.
#[inline(never)]
pub(crate) fn touched(at: u32, refused: bool) -> Touch {
    long(|v, b| v.touch(b, at, refused))
}

/// `f` on the memory itself behind `n` bytes at `at` in a long view, a part
/// at a time (its place, how much; how much it did: less ends it); how much
/// in all. The kernel writes no memory it would have to bring in first.
#[inline(never)]
#[optimize(size)]
fn through(
    at: u32,
    n: u32,
    into: bool,
    mut f: impl FnMut(u32, u32) -> Result<u32, u32>,
) -> Result<u32, u32> {
    let mut done = 0;
    while done < n {
        let here = at + done;
        let (memory, len) = match long(|v, b| v.hold(b, here, into)) {
            Ok((memory, len)) => (memory, len.min(n - done)),
            Err(Touch::Later) => {
                let _ = sleep(crate::calls::HZ / 5_000);
                continue;
            }
            Err(_) => return Err(BAD_PARAMETER),
        };
        let r = f(memory, len);
        long(|v, _| v.done(here));
        let got = r?;
        done += got;
        if got < len {
            break;
        }
    }
    Ok(done)
}

impl Store for Blocks {
    fn more(&mut self, must: bool) -> Option<u32> {
        /// Pieces a block, and what is left for the program's own blocks.
        const MANY: u32 = 16;
        const SPARE: u32 = 8 << 20;
        if self.left == 0 {
            self.all.try_reserve(1).ok()?;
            let block = |n: u32| {
                // (one more, for a start on a piece)
                let p = malloc(((n + 1) * views::STEP) as usize) as usize;
                (p != 0).then_some((p, n))
            };
            let got = if room() > SPARE + (MANY + 1) * views::STEP {
                block(MANY)
            } else {
                None
            };
            let (p, n) = got.or_else(|| if must { block(1) } else { None })?;
            self.all.push(p);
            self.next = (p as u32).next_multiple_of(views::STEP);
            self.left = n;
        }
        let at = self.next;
        self.next += views::STEP;
        self.left -= 1;
        Some(at)
    }

    fn read(&mut self, h: u32, from: u32, memory: u32, n: u32) -> Option<bool> {
        let blank = file(h, |o| o.blank(from, n))?;
        if !blank {
            carried(h, from, memory as usize, n, false).ok()?;
        }
        let has = if blank { 0 } else { n };
        // SAFETY: the rest of a piece of ours nobody reaches.
        unsafe {
            (memory as *mut u8)
                .add(has as usize)
                .write_bytes(0, (views::STEP - has) as usize);
        }
        Some(!blank)
    }

    fn nothing(&mut self, h: u32, from: u32, memory: u32, n: u32) -> bool {
        file(h, |o| o.blank(from, n)) == Some(true)
            // SAFETY: a piece of ours, whole, which nobody writes now.
            && unsafe {
                core::slice::from_raw_parts(memory as usize as *const u32, (n / 4) as usize)
            }
            .iter()
            .all(|&w| w == 0)
    }

    fn write(&mut self, h: u32, from: u32, memory: u32, n: u32) -> bool {
        carried(h, from, memory as usize, n, true).is_ok()
    }

    fn put(&mut self, at: u32, memory: u32, write: bool) -> bool {
        // SAFETY: a piece of a block of ours, only reached here again after
        // `take`.
        unsafe { view_put(at, memory, write) }
    }

    fn take(&mut self, at: u32) {
        view_take(at);
    }
}

/// The long view at `at` ends; its memory is the heap's again with the last.
#[optimize(size)]
fn long_ended(at: u32) {
    long(|v, b| {
        if v.close(b, at) {
            for p in core::mem::take(&mut b.all) {
                free(p as *mut c_void);
            }
            b.left = 0;
        }
    });
}

/// `v` read from its file, or written back to it.
fn carry(v: View, back: bool) -> Result<(), u32> {
    carried(v.file, v.from, v.at, v.len, back)
}

/// `len` bytes of the file `h` from `from`, to or from memory at `at`, the
/// file's own place left where it was.
#[optimize(size)]
fn carried(h: u32, from: u32, at: usize, len: u32, back: bool) -> Result<(), u32> {
    file(h, |o| {
        let was = (o.at, o.end);
        o.at = from;
        // SAFETY: a view's memory is `len` long, and the program's.
        let r = unsafe {
            if back {
                o.write(at as *const u8, len)
            } else {
                let got = o.read(at as *mut u8, len);
                got.and_then(|n| if n == len { Ok(()) } else { Err(READ_FAULT) })
            }
        };
        (o.at, o.end) = was;
        r
    })
    .unwrap_or(Err(BAD_HANDLE))
}

/// `MapViewOfFile`.
#[optimize(size)]
pub extern "C" fn map_view(h: u32, access: u32, high: u32, low: u32, len: usize) -> usize {
    /// `FILE_MAP_WRITE`.
    const WRITE: u32 = 2;
    let made = || {
        if high != 0 {
            return Err(BAD_PARAMETER);
        }
        let (m, v) = MAPS.with(|t| t.look(h, access & WRITE != 0, low, len as u32))?;
        let whole = m.file == maps::NO_FILE;
        let long = !whole && v.len >= LONG;
        let at = if whole {
            m.base + low as usize
        } else if long {
            let span = Span {
                file: v.file,
                from: v.from,
                len: v.len,
                write: v.write,
            };
            self::long(|all, _| all.open(span)).unwrap_or(0) as usize
        } else {
            malloc(v.len as usize) as usize
        };
        let r = if at == 0 {
            Err(maps::NO_ROOM)
        } else if !whole && !long {
            let mut to = v;
            to.at = at;
            carry(to, false)
        } else {
            Ok(())
        };
        let r = r.and_then(|()| {
            let kept = MAPS.with(|t| t.seen(v, at));
            kept.then_some(at).ok_or(maps::NO_ROOM)
        });
        if r.is_err() {
            if long && at != 0 {
                long_ended(at as u32);
            } else if !whole {
                free(at as *mut c_void);
            }
            ended(MAPS.with(|t| t.let_go(v)));
        }
        r
    };
    made().unwrap_or_else(|e| {
        set_last_error(e);
        0
    })
}

/// What the program wrote in the view at `at` goes to its file.
#[optimize(size)]
fn view_back(at: usize) -> Result<View, u32> {
    let v = MAPS.with(|t| t.at(at)).ok_or(maps::BAD_ADDRESS)?;
    if paged(at as u32) {
        if v.write && !long(|all, b| all.flush(b, at as u32)) {
            return Err(WRITE_FAULT);
        }
    } else if v.write && v.file != maps::NO_FILE {
        carry(v, true)?;
    }
    Ok(v)
}

/// `FlushViewOfFile`: the whole view, whatever part is named.
#[optimize(size)]
pub extern "C" fn flush_view(at: usize, _len: usize) -> c_int {
    let done = view_back(at).and_then(|v| {
        if v.write && v.file != maps::NO_FILE {
            file(v.file, Open::keep).unwrap_or(Err(BAD_HANDLE))
        } else {
            Ok(())
        }
    });
    told(Some(done))
}

/// `UnmapViewOfFile`. It ends even if what was written can't be kept, and
/// says so.
#[optimize(size)]
pub extern "C" fn unmap_view(at: usize) -> c_int {
    let Some(v) = MAPS.with(|t| t.at(at)) else {
        set_last_error(maps::BAD_ADDRESS);
        return 0;
    };
    let kept = view_back(at);
    dropped(at, v);
    told(Some(kept.map(|_| ())))
}

/// The view `v` at `at` is none any more, whatever its file hasn't.
#[optimize(size)]
fn dropped(at: usize, v: View) {
    let m = MAPS.with(|t| {
        t.drop_view(at);
        t.let_go(v)
    });
    if paged(at as u32) {
        long_ended(at as u32);
    } else if v.file != maps::NO_FILE {
        free(at as *mut c_void);
    }
    ended(m);
}

#[optimize(size)]
fn attributes_of(a: &About) -> u32 {
    if a.folder {
        ATTRIBUTE_FOLDER
    } else {
        ATTRIBUTE_FILE
    }
}

#[optimize(size)]
pub unsafe extern "C" fn attributes(name: *const u16) -> u32 {
    // SAFETY: the program's string.
    unsafe { entry(name) }.map_or(NONE, |(_, a)| attributes_of(&a))
}

#[optimize(size)]
pub unsafe extern "C" fn module_file_name(module: u32, to: *mut u16, room: u32) -> u32 {
    let mut own = [0; LONGEST];
    let n = if module == 0 || module == PROGRAM_VA {
        disk().own_path(&mut own)
    } else {
        0
    };
    if n == 0 || to.is_null() {
        set_last_error(if n == 0 { NOT_FOUND } else { BAD_PARAMETER });
        return 0;
    }
    // SAFETY: the program's own memory, as long as it says.
    unsafe { letters(&own[..n], to, room as usize) as u32 }
}

/// `WIN32_FIND_DATAW` as Windows CE has it.
#[repr(C)]
pub struct Found {
    attributes: u32,
    /// Made, last read, last written: not known yet, so 0.
    times: [u32; 6],
    size_high: u32,
    size: u32,
    oid: u32,
    name: [u16; LONGEST],
}

const _: () = assert!(size_of::<Found>() == 560);

/// The search's next to `to`; whether there was one.
///
/// # Safety
/// `to` is a [`Found`] of the program's.
#[optimize(size)]
unsafe fn next_found(s: &mut Search, to: *mut Found) -> bool {
    // SAFETY: the block `find_first` made and filled, this search's own.
    let path = unsafe { core::slice::from_raw_parts(s.path as *const u8, s.len) };
    let mut name = [0; LONGEST];
    let Some((k, a)) = disk()
        .next(path, s.from)
        .and_then(|k| Some((k, disk().about(k, &mut name)?)))
    else {
        return false;
    };
    s.from = k + 1;
    // SAFETY: the caller's; every field is plain numbers.
    unsafe {
        core::ptr::write_bytes(to.cast::<u8>(), 0, size_of::<Found>());
        (&raw mut (*to).attributes).write_unaligned(attributes_of(&a));
        (&raw mut (*to).size).write_unaligned(a.size);
        letters(&name[..a.name], (&raw mut (*to).name).cast(), LONGEST);
    }
    true
}

#[optimize(size)]
pub unsafe extern "C" fn find_first(name: *const u16, to: *mut Found) -> u32 {
    let copy = |p: &[u8]| {
        let at = malloc(p.len().max(1)).cast::<u8>();
        if at.is_null() {
            return None;
        }
        // SAFETY: a block of that many bytes, just made.
        unsafe { core::ptr::copy_nonoverlapping(p.as_ptr(), at, p.len()) };
        Some(Search {
            path: at as usize,
            len: p.len(),
            from: 0,
        })
    };
    // SAFETY: the program's string.
    let Some(Some(mut s)) = (unsafe { path(name, copy) }) else {
        set_last_error(NOT_FOUND);
        return NONE;
    };
    // SAFETY: the program's own memory.
    let any = unsafe { next_found(&mut s, to) };
    let h = if any {
        keep(What::Search(s))
    } else {
        set_last_error(NOT_FOUND);
        None
    };
    if h.is_none() {
        free(s.path as *mut c_void);
    }
    h.unwrap_or(NONE)
}

#[optimize(size)]
pub unsafe extern "C" fn find_next(h: u32, to: *mut Found) -> c_int {
    let Some((k, mut what)) = borrow(h) else {
        return 0;
    };
    let (any, error) = match &mut what {
        // SAFETY: the program's own memory.
        What::Search(s) => (unsafe { next_found(s, to) }, NO_MORE),
        _ => (false, BAD_HANDLE),
    };
    put_back(k, what);
    if !any {
        set_last_error(error);
    }
    c_int::from(any)
}

#[optimize(size)]
pub extern "C" fn find_close(h: u32) -> c_int {
    match close(h) {
        Some(ok) => c_int::from(ok),
        None => {
            set_last_error(BAD_HANDLE);
            0
        }
    }
}

// ---- C's streams: a `FILE *` is the handle --------------------------------

/// # Safety
/// Both are null or strings of the program's.
#[optimize(size)]
unsafe fn stream<T: Char>(name: *const T, mode: *const T) -> u32 {
    // SAFETY: the caller's.
    let Some(Some(mode)) = (unsafe { path(mode, lines::mode) }) else {
        set_last_error(BAD_PARAMETER);
        return 0;
    };
    // SAFETY: the caller's.
    unsafe { open(name, mode) }.map_or(0, |(h, _)| h)
}

#[optimize(size)]
pub unsafe extern "C" fn fopen(name: *const u8, mode: *const u8) -> u32 {
    // SAFETY: the program's strings.
    unsafe { stream(name, mode) }
}

#[optimize(size)]
pub unsafe extern "C" fn wfopen(name: *const u16, mode: *const u16) -> u32 {
    // SAFETY: the program's strings.
    unsafe { stream(name, mode) }
}

/// A stream shut and another in its place: the program's debug lines sent to
/// a file is what it is used for, by the answer.
#[optimize(size)]
pub unsafe extern "C" fn wfreopen(name: *const u16, mode: *const u16, h: u32) -> u32 {
    close(h);
    // SAFETY: the program's strings.
    unsafe { stream(name, mode) }
}

/// The program's own three streams ([`standard`]): 0 nothing typed, 1 and 2
/// what it says, which goes to the run log. Why a program gives up is said
/// there and nowhere else; on Windows Mobile, with no console, it is lost.
const STANDARD: u32 = 0xCE05_0000;

/// Whether `h` is one a program speaks on.
const fn speaks(h: u32) -> bool {
    h == STANDARD + 1 || h == STANDARD + 2
}

/// `_getstdfilex`: which; 0: there is none.
pub extern "C" fn standard(which: u32) -> u32 {
    if which < 3 { STANDARD + which } else { 0 }
}

/// What the program says, a line at a time, to the run log.
struct Speech {
    line: [u8; 200],
    n: usize,
    /// The lines left: a run log is no place for each frame's.
    left: u32,
}

static SPEECH: crate::threads::Shared<Speech> = crate::threads::Shared::new(Speech {
    line: [0; 200],
    n: 0,
    left: 200,
});

impl Speech {
    fn put(&mut self, c: u8) {
        if c >= 0x20 && self.n < self.line.len() {
            self.line[self.n] = if c < 0x7F { c } else { b'?' };
            self.n += 1;
        }
        if c == b'\n' || self.n == self.line.len() {
            self.end();
        }
    }
    #[optimize(size)]
    fn end(&mut self) {
        if self.n > 0 && self.left > 0 {
            self.left -= 1;
            rp_hal_user::log(b"ce: it says: ");
            rp_hal_user::log(&self.line[..self.n]);
            rp_hal_user::log(b"\n");
        }
        self.n = 0;
    }
}

/// `n` bytes at `from` said.
///
/// # Safety
/// They are the program's.
#[optimize(size)]
unsafe fn say(from: *const u8, n: u32) {
    for i in 0..n as usize {
        // SAFETY: the caller's. (Not with the lock held: a bad address
        // faults here.)
        let c = unsafe { from.add(i).read() };
        SPEECH.with(|s| s.put(c));
    }
}

/// A stream's number is itself.
#[optimize(size)]
pub extern "C" fn file_number(h: u32) -> u32 {
    h
}

/// `CopyFileW`: a piece at a time through a small block, `only_new`: not
/// over one that is there.
#[optimize(size)]
pub unsafe extern "C" fn copy_file(from: *const u16, to: *const u16, only_new: u32) -> c_int {
    const EXISTS: u32 = 80;
    static READ: [u16; 3] = [b'r' as u16, b'b' as u16, 0];
    static WRITE: [u16; 3] = [b'w' as u16, b'b' as u16, 0];
    // SAFETY: the program's strings, and ours.
    unsafe {
        if only_new != 0 && entry(to).is_some() {
            set_last_error(EXISTS);
            return 0;
        }
        let a = stream(from, READ.as_ptr());
        if a == 0 {
            return 0;
        }
        let b = stream(to, WRITE.as_ptr());
        let room = malloc(BUFFER as usize).cast::<u8>();
        let mut whole = b != 0 && !room.is_null();
        while whole {
            let n = fread(room, 1, BUFFER, a);
            if n == 0 {
                break;
            }
            whole = fwrite(room, 1, n, b) == n;
        }
        free(room.cast());
        fclose(a);
        // (its last page goes to the card as it shuts)
        whole &= b != 0 && fclose(b) == 0;
        c_int::from(whole)
    }
}

/// `SetFileAttributesW`: none of them is kept; whether there is such a file.
#[optimize(size)]
pub unsafe extern "C" fn set_attributes(name: *const u16, _to: u32) -> c_int {
    // SAFETY: the program's string.
    c_int::from(unsafe { entry(name) }.is_some())
}

/// `BY_HANDLE_FILE_INFORMATION` as Windows CE has it: its kind, three times
/// (not known: 0), the card, its size, its names, its number, its object.
#[optimize(size)]
pub unsafe extern "C" fn about_handle(h: u32, to: *mut [u32; 14]) -> c_int {
    let Some(size) = file(h, |o| o.size) else {
        return 0;
    };
    let mut all = [0; 14];
    all[0] = ATTRIBUTE_FILE;
    all[9] = size;
    all[10] = 1;
    all[12] = h;
    // SAFETY: the program's own memory.
    unsafe { to.write_unaligned(all) };
    1
}

const EOF: c_int = -1;

#[optimize(size)]
pub extern "C" fn fclose(h: u32) -> c_int {
    if close(h) == Some(true) { 0 } else { EOF }
}

pub unsafe extern "C" fn fread(to: *mut u8, each: u32, n: u32, h: u32) -> u32 {
    let Some(all) = each.checked_mul(n).filter(|&all| all > 0) else {
        return 0;
    };
    let got = file(h, |o| {
        let mut got = 0;
        if o.text {
            while got < all
                && let Some(b) = o.character()
            {
                // SAFETY: the program's own memory, `all` bytes of it.
                unsafe { to.add(got as usize).write(b) };
                got += 1;
            }
            return got;
        }
        // SAFETY: as above.
        match unsafe { o.read(to, all) } {
            Ok(n) => {
                o.end |= n < all;
                n
            }
            Err(e) => {
                set_last_error(e);
                0
            }
        }
    });
    got.unwrap_or(0) / each
}

#[optimize(size)]
pub unsafe extern "C" fn fwrite(from: *const u8, each: u32, n: u32, h: u32) -> u32 {
    let Some(all) = each.checked_mul(n).filter(|&all| all > 0) else {
        return 0;
    };
    // SAFETY: the program's own memory, `all` bytes of it.
    if unsafe { put_all(from, all, h) } {
        n
    } else {
        0
    }
}

/// # Safety
/// `from` is `n` bytes of the program's.
#[optimize(size)]
unsafe fn put_all(from: *const u8, n: u32, h: u32) -> bool {
    if speaks(h) {
        // SAFETY: the caller's.
        unsafe { say(from, n) };
        return true;
    }
    let r = file(h, |o| {
        if !o.text {
            // SAFETY: the caller's.
            return unsafe { o.write(from, n) };
        }
        // SAFETY: the caller's.
        (0..n as usize).try_for_each(|i| o.put(unsafe { from.add(i).read() }))
    });
    told(r) != 0
}

#[optimize(size)]
pub unsafe extern "C" fn fputs(s: *const u8, h: u32) -> c_int {
    // SAFETY: the program's string.
    if unsafe { put_all(s, len(s) as u32, h) } {
        0
    } else {
        EOF
    }
}

#[optimize(size)]
pub extern "C" fn fputc(c: c_int, h: u32) -> c_int {
    if speaks(h) {
        SPEECH.with(|s| s.put(c as u8));
        return c & 0xFF;
    }
    if told(file(h, |o| o.put(c as u8))) != 0 {
        c & 0xFF
    } else {
        EOF
    }
}

/// What `run` puts, to the stream `h`; what it gives, or less than 0.
pub(crate) fn print(h: u32, run: &mut dyn FnMut(&mut dyn FnMut(u8)) -> i32) -> i32 {
    if speaks(h) {
        return run(&mut |c| SPEECH.with(|s| s.put(c)));
    }
    let mut n = 0;
    let ok = told(file(h, |o| {
        let mut r = Ok(());
        n = run(&mut |c| {
            if r.is_ok() {
                r = o.put(c);
            }
        });
        r
    }));
    if ok != 0 { n } else { EOF }
}

/// Of no stream: of all.
#[optimize(size)]
pub extern "C" fn fflush(h: u32) -> c_int {
    if speaks(h) {
        return 0;
    }
    let mut ok = true;
    if h == 0 {
        every(|h| ok &= flush_file(h) != 0);
    } else {
        ok = flush_file(h) != 0;
    }
    if ok { 0 } else { EOF }
}

pub extern "C" fn fgetc(h: u32) -> c_int {
    file(h, Open::character).flatten().map_or(EOF, c_int::from)
}

#[optimize(size)]
pub unsafe extern "C" fn fgets(to: *mut c_char, room: c_int, h: u32) -> *mut c_char {
    let Some(most) = usize::try_from(room).ok().and_then(|n| n.checked_sub(1)) else {
        return core::ptr::null_mut();
    };
    let got = file(h, |o| {
        let mut n = 0;
        while n < most
            && let Some(b) = o.character()
        {
            // SAFETY: the program's own memory, `room` bytes of it.
            unsafe { to.cast::<u8>().add(n).write(b) };
            n += 1;
            if b == b'\n' {
                break;
            }
        }
        n
    });
    match got {
        Some(n) if n > 0 => {
            // SAFETY: at most the last of the `room` bytes.
            unsafe { to.cast::<u8>().add(n).write(0) };
            to
        }
        _ => core::ptr::null_mut(),
    }
}

#[optimize(size)]
pub extern "C" fn feof(h: u32) -> c_int {
    c_int::from(file(h, |o| o.end).unwrap_or(false))
}

/// `ungetc`: a character back. It is the one just read, by every use there
/// is for it: a step back in the file, not a copy kept.
#[optimize(size)]
pub extern "C" fn ungetc(c: c_int, h: u32) -> c_int {
    const FROM_HERE: u32 = 1;
    if c == EOF || fseek(h, -1, FROM_HERE) != 0 {
        EOF
    } else {
        c & 0xFF
    }
}

#[optimize(size)]
pub extern "C" fn fseek(h: u32, by: i32, from: u32) -> c_int {
    match file(h, |o| seek(o, i64::from(by), from)) {
        Some(Ok(_)) => 0,
        Some(Err(e)) => {
            set_last_error(e);
            EOF
        }
        None => EOF,
    }
}

#[optimize(size)]
pub extern "C" fn ftell(h: u32) -> i32 {
    file(h, |o| o.at as i32).unwrap_or(-1)
}

// ---- the loader's own -----------------------------------------------------

/// A block of the process's heap, given back when dropped.
pub struct Block(usize, usize);

impl Block {
    /// `n` zeroed bytes; `None` if there aren't that many.
    #[must_use]
    #[optimize(size)]
    pub fn new(n: usize) -> Option<Self> {
        let p = malloc(n.max(1));
        if p.is_null() {
            return None;
        }
        // SAFETY: a block of at least `n` bytes, just made.
        unsafe { core::ptr::write_bytes(p.cast::<u8>(), 0, n) };
        Some(Self(p as usize, n))
    }

    /// Its bytes.
    #[optimize(size)]
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the block's own `n` bytes, filled by `new`; `&mut self`
        // keeps them this borrow's alone.
        unsafe { core::slice::from_raw_parts_mut(self.0 as *mut u8, self.1) }
    }
}

impl Drop for Block {
    #[optimize(size)]
    fn drop(&mut self) {
        free(self.0 as *mut c_void);
    }
}

/// Entry `k` of the list read by the loader.
pub struct Reader(Open);

impl Reader {
    /// Of a file of `size` bytes.
    #[must_use]
    #[optimize(size)]
    pub fn new(k: u32, size: u32) -> Self {
        Self(Open::new(k, size, false))
    }

    /// Fills `to` from byte `at`; whether the file holds that much and the
    /// card gave it.
    pub fn read(&mut self, at: u32, to: &mut [u8]) -> bool {
        self.0.at = at;
        let n = to.len() as u32;
        // SAFETY: `to`'s own bytes.
        let got = unsafe { self.0.read(to.as_mut_ptr(), n) };
        got == Ok(n)
    }
}

impl Drop for Reader {
    #[optimize(size)]
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}

/// The process's heap, for what the program above this crate keeps
/// (`#[global_allocator]`).
pub struct Heap;

// SAFETY: a block of `malloc`'s, 8-aligned (larger alignments refused), no
// other's until `free` has it back.
unsafe impl core::alloc::GlobalAlloc for Heap {
    #[optimize(size)]
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        if l.align() > 8 {
            return core::ptr::null_mut();
        }
        malloc(l.size()).cast()
    }

    #[optimize(size)]
    unsafe fn dealloc(&self, p: *mut u8, _: core::alloc::Layout) {
        free(p.cast());
    }
}
