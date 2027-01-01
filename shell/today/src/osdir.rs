//! The radio's directory read by the X51v itself (R1020; the reader, the
//! lines and the card's file are [`rp_player::radiodir`], host-tested):
//! Music's radio pages answered here when it has no LegacySync (its open
//! with no address), from the lists kept on the card; a list not there yet,
//! or a day old, read from radio-browser.info over the radio's connection
//! while nobody else has it (no station, no LegacySync), a piece a pass,
//! its lines on the card as they come.
//!
//! Rule 0: see the module it drives. The connection is the station's, as
//! the phone apps' directory reads share theirs: a station or LegacySync
//! wanting it takes it back at once, the read given up (begun again the
//! next time a page asks), and a station playing never waits for a list.

use rp_fat::AnyVolume;
use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_player::radiodir::{self as dir, Head, Kind, List, Reader, Writer};
use rp_player::radionew::{self, Changes, Ids, Next, Update};
use rp_today::claimed::{self, Claim, Of};
use rp_today::listram;
use rp_today::stream::Now;

use crate::image::Card;
use crate::lent::Lent;

/// What the dial says with no way to the directory.
const NOT_CONNECTED: &[u8] = b"Not connected: dock it or join Wi-Fi to find stations";
/// A part's answer awaited before the next mirror is asked.
const PART_MS: u64 = 20_000;
/// The connection waited for while a station or LegacySync has it.
const BUSY_MS: u64 = 30_000;
/// The answer's bytes read in one pass at most (the loop's pace kept).
const PASS: usize = 8 * 1024;
/// A search's file (the lists' are [`List::path`]).
const FOUND_PATH: &str = "RetroPane/Radio/found.rpd";

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    List(List),
    Find,
    /// R1055: the stations changed since the catalog was made.
    News,
}

impl What {
    const fn slot(self) -> usize {
        match self {
            Self::List(List::Popular) => 0,
            Self::List(List::Genres) => 1,
            Self::List(List::Places) => 2,
            // (the news has no index of its own: never a slot)
            Self::Find | Self::News => 3,
        }
    }
    const fn path(self) -> &'static str {
        match self {
            Self::List(l) => l.path(),
            Self::Find => FOUND_PATH,
            Self::News => radionew::PATH,
        }
    }
    const fn parts(self) -> u8 {
        match self {
            Self::List(l) => l.parts(),
            Self::Find | Self::News => 1,
        }
    }
    const fn per_part(self) -> usize {
        match self {
            Self::List(l) => l.per_part(),
            Self::Find | Self::News => dir::FOUND,
        }
    }
    const fn most(self) -> usize {
        match self {
            Self::List(l) => l.most(),
            Self::Find => dir::HEAD + dir::LINE_MAX * dir::FOUND,
            Self::News => radionew::ROOM,
        }
    }
}

/// Where the list being read is written.
#[derive(Clone, Copy)]
enum Space {
    /// (its own from the first pass on: a read takes minutes, and other
    /// files are put on the card meanwhile, R1162)
    Card(Claim),
    Ram(usize),
}

/// A country's code and its name, as the places list reads them first.
type Place = ([u8; 2], [u8; 32], u8);

struct Fetch {
    what: What,
    part: u8,
    tries: u8,
    /// The connection's count as it opened (`None`: not opened yet).
    links: Option<u32>,
    /// Bytes of this part's answer came.
    began: bool,
    since: u64,
    /// This part's lines kept.
    kept: usize,
    reader: Reader,
    writer: Writer,
    staged: Option<Space>,
    places: [Place; dir::PLACES],
    n_places: u8,
    /// A search's words.
    words: ([u8; 64], u8),
    /// R1052: the list's first, short read (none kept yet).
    short: bool,
}

impl Fetch {
    /// None under way: all zeros, so the state lies in zeroed RAM, not
    /// in the image.
    const fn idle() -> Self {
        Self {
            what: What::List(List::Popular),
            short: false,
            part: 0,
            tries: 0,
            links: None,
            began: false,
            since: 0,
            kept: 0,
            reader: Reader::new(),
            writer: Writer::new(false),
            staged: None,
            places: [([0; 2], [0; 32], 0); dir::PLACES],
            n_places: 0,
            words: ([0; 64], 0),
        }
    }
}

struct Dir {
    /// Music opened its radio with no LegacySync: its asks are answered here.
    local: bool,
    ask: [u8; 200],
    ask_n: u8,
    /// The ask waiting isn't a page (a sleeve, a play): refused.
    other: bool,
    /// The lists' indexes as read off the card this run, and whether the
    /// card was looked at for each.
    heads: [Head; 4],
    looked: [bool; 4],
    fetch: Fetch,
    /// A read under way (`fetch` is it).
    on: bool,
    /// The last read that failed (its slot and one), and why (said once,
    /// then asked again). Kept so, not as an `Option` of both, so the
    /// state is all zeros: zeroed RAM, not bytes in the image.
    failed: Option<&'static [u8]>,
    failed_at: u8,
    /// The words the search's file holds.
    found: ([u8; 64], u8),
    mirror: u8,
    /// When Music last waited on a list not kept yet (ms).
    polled: u32,
    /// The day a gone station last had the lists read again, plus one.
    gone_day: u32,
    /// R1055: the catalog's header, once looked for this run.
    cat: Option<dir::Catalog>,
    cat_looked: bool,
    /// No card is in: the lists are RAM's.
    ram: bool,
}

const IDLE: Dir = Dir {
    local: false,
    ask: [0; 200],
    ask_n: 0,
    other: false,
    heads: [Head::new(); 4],
    looked: [false; 4],
    fetch: Fetch::idle(),
    on: false,
    failed: None,
    failed_at: 0,
    found: ([0; 64], 0),
    mirror: 0,
    polled: 0,
    gone_day: 0,
    cat: None,
    cat_looked: false,
    ram: false,
};

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Dir>() + crate::lent::needs::<News>();
/// The directory's state, used with interrupts on (its passes read the
/// card and the Wi-Fi: [`Lent`]).
static D: Lent<Dir> = Lent::new();

/// Where the lists are kept: the card, or with none in, RAM.
enum Home<'a> {
    Card(&'a mut Card, u32),
    /// (the installed set is there all the same: [`crate::osrom`])
    Ram(Option<(&'a mut Card, u32)>),
}

impl<'a> Home<'a> {
    fn of(card: Option<(&'a mut Card, u32)>) -> Self {
        // (the emulator's run with no card: Music's own program is on it
        // until the OS is in ROM, so only the radio is told there is none)
        const NONE: bool = option_env!("RP_TODAY_RADIO_NO_CARD").is_some();
        match card {
            Some((c, s)) if !NONE => Self::Card(c, s),
            set => Self::Ram(set),
        }
    }

    /// Where the installed set is read from.
    fn set(&mut self) -> Option<(&mut Card, u32)> {
        match self {
            Self::Card(c, s) | Self::Ram(Some((c, s))) => Some((&mut **c, *s)),
            Self::Ram(None) => None,
        }
    }
}

/// The lists' room in RAM ([`rp_today::listram`]).
enum Room {
    /// Not made yet, or refused by the kernel.
    None,
    /// The kernel's until a list is asked for with no card.
    Lent(rp_kernel_os::PoolLoan),
    Held(&'static mut [u8]),
}

static ROOM: rt::Global<Room> = rt::Global::new(Room::None);

/// The lists' room, whole pages of the pool, lent to the kernel until it is
/// wanted.
pub fn give(words: &'static mut [u32]) {
    let lent = rp_kernel_os::pool_loan(words);
    if let Err(why) = &lent {
        let _ = rp_logln!(RunLog, "radio: the lists' room refused: {why}");
    }
    ROOM.with(|r| *r = lent.map_or(Room::None, Room::Lent));
}

/// The lists' room taken back from the kernel: `false` while memory is
/// short (tried again at the next ask).
fn hold_room() -> bool {
    let (now, ok) = match ROOM.with(|r| core::mem::replace(r, Room::None)) {
        Room::Lent(l) => match rp_kernel_os::pool_reclaim(l) {
            Ok(w) => (Room::Held(rp_hal_mem::words_as_bytes_mut(w)), true),
            Err(l) => (Room::Lent(l), false),
        },
        r => {
            let held = matches!(r, Room::Held(_));
            (r, held)
        }
    };
    ROOM.with(|r| *r = now);
    ok
}

/// A card is in: the lists' room the kernel's again.
fn lend_room() {
    match ROOM.with(|r| core::mem::replace(r, Room::None)) {
        Room::Held(b) => {
            if let Some(w) = rp_hal_mem::bytes_as_words_mut(b) {
                give(w);
            }
        }
        other => ROOM.with(|r| *r = other),
    }
}

/// `f` with the lists' room (empty while it is the kernel's), interrupts
/// on, as [`crate::osradio::with_body`].
fn with_room<T>(f: impl FnOnce(&mut [u8]) -> T) -> T {
    match ROOM.with(|r| core::mem::replace(r, Room::None)) {
        Room::Held(b) => {
            let t = f(b);
            ROOM.with(|r| *r = Room::Held(b));
            t
        }
        other => {
            ROOM.with(|r| *r = other);
            f(&mut [])
        }
    }
}

/// List `what`'s room there: its first, short read has its own, shown while
/// the whole one is written.
const fn ram_slot(what: What, short: bool) -> usize {
    what.slot() + if short { 4 } else { 0 }
}

/// A card went in or came out: what was known of the other's lists is
/// forgotten, and a read under way let go.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn at_home(d: &mut Dir, home: &Home<'_>) {
    let ram = matches!(home, Home::Ram(_));
    if d.ram == ram {
        return;
    }
    d.ram = ram;
    if core::mem::take(&mut d.on) {
        crate::osradio::fetch_done();
    }
    d.fetch.staged = None;
    d.heads.fill(Head::new());
    d.looked = [false; 4];
    d.found.1 = 0;
    (d.cat, d.cat_looked) = (None, false);
    d.failed = None;
    if !ram {
        lend_room();
    }
}
/// Whether a list is being read, kept apart: asked by the Wi-Fi while a
/// pass has the state.
static READING: rt::Global<bool> = rt::Global::new(false);

fn idle() -> Dir {
    IDLE
}

/// Music's radio opened with no LegacySync (`open` with no address).
pub fn open() {
    D.with(idle, |d| d.local = true);
}

/// Music's `shut`: whether it was the directory's (nothing more to do).
pub fn shut() -> bool {
    D.with(idle, |d| core::mem::take(&mut d.local))
        .unwrap_or(false)
}

/// Whether Music's asks are the directory's.
#[must_use]
pub fn local() -> bool {
    D.with(idle, |d| d.local).unwrap_or(false)
}

/// Whether a list is being read (the Wi-Fi radio kept awake for it, as for
/// a station: dozing, each frame would wait for a beacon).
#[must_use]
pub fn fetching() -> bool {
    READING.with(|r| *r)
}

/// R1046: a radio page asked (`page r=genres&from=50`), the directory
/// Music's for it whatever was opened last; answered by [`take`].
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn open_ask(words: &str) -> bool {
    open();
    ask(words)
}

/// Music asked, in LegacySync's words: see [`open_ask`].
pub fn ask(words: &str) -> bool {
    D.with(idle, |d| {
        let page = words.strip_prefix("page ").map(str::as_bytes);
        d.other = page.is_none();
        let q = page.unwrap_or(&[]);
        let n = q.len().min(d.ask.len());
        d.ask[..n].copy_from_slice(&q[..n]);
        d.ask_n = n as u8;
        true
    })
    .unwrap_or(false)
}

/// The day (since 1970), once the date is known (0: not yet).
fn today() -> u32 {
    crate::ostls::utc_now().map_or(0, |s| (s / 86_400) as u32)
}

/// Music's `take <from>`: the answer once it is in (four bytes of its
/// length, then its bytes from `from`, as far as `out` has room), or why
/// not; `None` while it is read. `card`: the card and its volume's start.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn take(
    card: Option<(&mut Card, u32)>,
    now: u64,
    from: usize,
    out: &mut [u8],
) -> Option<Result<usize, usize>> {
    let r = D.with(idle, |d| {
        let why = |out: &mut [u8], w: &[u8]| {
            let n = w.len().min(out.len());
            out[..n].copy_from_slice(&w[..n]);
            Some(Err(n))
        };
        if core::mem::take(&mut d.other) {
            return why(out, b"Sleeves come with LegacySync");
        }
        let home = &mut Home::of(card);
        at_home(d, home);
        rp_hal_x51v::cardsink::settle_sd();
        pump(d, home, now);
        let mut q = [0u8; 200];
        let qn = usize::from(d.ask_n);
        q[..qn].copy_from_slice(&d.ask[..qn]);
        let q = &q[..qn];
        let mut words = [0u8; 64];
        let (what, wn) = match (dir::list_of(q), dir::find_of(q, &mut words)) {
            (Some(l), _) => (What::List(l), 0),
            (None, Some(n)) => (What::Find, n),
            _ => return why(out, b"No such list"),
        };
        let words = &words[..wn];
        // R1055: a search answered from the catalog kept here, offline
        if what == What::Find
            && &d.found.0[..usize::from(d.found.1)] != words
            && let Home::Card(card, start) = home
        {
            find_local(d, card, *start, words);
        }
        // R1121: else in the installed set, which needs neither a card nor
        // a network
        if what == What::Find
            && &d.found.0[..usize::from(d.found.1)] != words
            && let Some(n) = from_rom(home, crate::osrom::Ask::Find(words), q, from, out)
        {
            return Some(Ok(n));
        }
        let has = load(d, what, home);
        // R1121: a list not read yet is the installed set's meanwhile
        let rom = match what {
            What::List(l) if !has => from_rom(home, crate::osrom::Ask::List(l), q, from, out),
            _ => None,
        };
        let fresh =
            has && {
                let (t, h) = (today(), &d.heads[what.slot()]);
                // (RAM's are this session's: never asked twice)
                h.day != dir::SHORT_DAY && (d.ram || t == 0 || h.day + 1 > t)
            } && (what != What::Find || &d.found.0[..usize::from(d.found.1)] == words);
        // R1052 (today-0265: a search waited 22 s behind the Genres read
        // ahead): what Music asks now goes first; the other read is let go
        // (its file never linked, read again later)
        if !fresh
            && d.on
            && (d.fetch.what != what || &d.fetch.words.0[..usize::from(d.fetch.words.1)] != words)
        {
            let _ = rp_logln!(
                RunLog,
                "radio: {} let go for {} at {now} ms (R1052)",
                d.fetch.what.path(),
                what.path()
            );
            d.on = false;
            crate::osradio::fetch_done();
        }
        if !fresh && !d.on {
            let at = core::mem::take(&mut d.failed_at);
            match d.failed.take() {
                // (said once: the next touch asks again)
                Some(said) if usize::from(at) == what.slot() + 1 && !has && rom.is_none() => {
                    return why(out, said);
                }
                _ => start_read(d, what, words, !has && rom.is_none()),
            }
        }
        if rom.is_some() {
            return rom.map(Ok);
        }
        if !has || !(fresh || what != What::Find) {
            d.polled = now as u32;
            return None;
        }
        // (stale, the list kept is shown while the new one is read)
        let (len_at, body) = out.split_at_mut(4);
        let n = answer(d, what, q, words, home, body)?;
        let from = from.min(n);
        body.copy_within(from..n, 0);
        len_at.copy_from_slice(&(n as u32).to_le_bytes());
        Some(Ok(4 + n - from))
    });
    note_reading();
    r.flatten()
}

/// The page `q` asks for from the installed set (R1121), as [`take`] gives
/// one: its length and its bytes from `from` on.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn from_rom(
    home: &mut Home<'_>,
    ask: crate::osrom::Ask<'_>,
    q: &[u8],
    from: usize,
    out: &mut [u8],
) -> Option<usize> {
    let (len_at, body) = out.split_at_mut_checked(4)?;
    let n = crate::osrom::page(home.set()?, ask, q, body)?;
    let from = from.min(n);
    body.copy_within(from..n, 0);
    len_at.copy_from_slice(&(n as u32).to_le_bytes());
    Some(4 + n - from)
}

/// The answer to `q` from list `what`'s file (index `h`) into `out`: its
/// length, `None` if the card couldn't give it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn answer(
    d: &Dir,
    what: What,
    q: &[u8],
    words: &[u8],
    home: &mut Home<'_>,
    out: &mut [u8],
) -> Option<usize> {
    let h = &d.heads[what.slot()];
    let mut from = |read: &mut dyn FnMut(u32, &mut [u8]) -> usize| match what {
        What::List(_) => dir::page(h, q, read, out).ok(),
        What::Find => {
            let places = Some(&d.heads[2]).filter(|h| h.total > 0);
            let k = dir::found_page(h, words, q, read, places, out);
            (k > 0).then_some(k)
        }
        What::News => None,
    };
    match home {
        Home::Card(card, start) => {
            let mut v = AnyVolume::mount(&mut **card, *start).ok()?;
            rp_today::cardread::with(|scratch| {
                from(&mut |off, b| read_at(&mut v, what.path(), off, b, scratch))
            })
        }
        Home::Ram(_) => with_room(|room| {
            let slot = ram_slot(what, h.day == dir::SHORT_DAY);
            from(&mut |off, b| listram::read(room, slot, off, b))
        }),
    }
}

/// R1055: `words` searched in the catalog kept where the OS lives, its
/// stations written as the search's file (as the directory's search
/// answer is): `false` with no catalog, or nothing found in it (the
/// directory asked then, as before).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn find_local(d: &mut Dir, card: &mut Card, start: u32, words: &[u8]) -> bool {
    let t0 = rt::ticks();
    let Ok(mut v) = AnyVolume::mount(&mut *card, start) else {
        return false;
    };
    let Some(c) = catalog(d, &mut v) else {
        return false;
    };
    let path = What::Find.path();
    let Ok(staged) = rp_today::cardread::with(|scratch| v.stage(path, What::Find.most(), scratch))
    else {
        return false;
    };
    // (the writer's sector buffer in its own static: the stack rule's
    // 4 KB a frame, the search's own working room beside it)
    FIND_W.with(|w| *w = Writer::new(false));
    let (mut reads, mut ok) = (0u32, true);
    let n = rp_today::cardread::with(|scratch| {
        // (the catalog's reads and the file's writes take turns on the
        // one volume: never at once)
        let vol = core::cell::RefCell::new((&mut v, scratch));
        let mut read = |off: u32, b: &mut [u8]| {
            reads += 1;
            let (v, scratch) = &mut *vol.borrow_mut();
            read_at(v, dir::CATALOG, off, b, scratch)
        };
        let mut read_new = |off: u32, b: &mut [u8]| {
            let (v, scratch) = &mut *vol.borrow_mut();
            read_at(v, radionew::PATH, off, b, scratch)
        };
        let mut each = |line: &[u8]| {
            let g = {
                let mut f = line.split(|&x| x == b'\t');
                let _ = (f.next(), f.next(), f.next());
                f.next().unwrap_or(&[])
            };
            ok &= FIND_W.with(|w| {
                w.add(line, g, &mut |sector, b| {
                    vol.borrow_mut().0.stage_write(&staged, sector, b).is_ok()
                })
            });
            ok
        };
        // R1055: with what changed since the catalog was made
        let n = N.with(News::none, |n| {
            let h = n.head.filter(|h| h.total > 0)?;
            Some(radionew::search(
                &c,
                (&h, &n.ids),
                words,
                &mut read,
                &mut read_new,
                &mut each,
            ))
        });
        match n.flatten() {
            Some(n) => n,
            None => dir::search(&c, words, &mut read, &mut each),
        }
    });
    let day = today();
    let len = ok
        .then(|| {
            FIND_W.with(|w| {
                w.finish(day, &mut |sector, b| {
                    v.stage_write(&staged, sector, b).is_ok()
                })
            })
        })
        .flatten();
    let mut s = staged;
    let linked = len.is_some_and(|len| {
        s.shorten(len).is_ok()
            && rp_today::cardread::with(|scratch| v.commit(path, s, scratch).is_ok())
    });
    let ms = rt::ticks().wrapping_sub(t0) / 3_250;
    let _ = rp_logln!(
        RunLog,
        "radio: \"{}\" searched in the catalog kept here: {n} stations in {ms} ms, {reads} reads (R1055){}",
        core::str::from_utf8(words).unwrap_or("?"),
        if linked || n == 0 { "" } else { ", NOT kept" }
    );
    if !linked {
        return false;
    }
    let k = What::Find.slot();
    (d.heads[k], d.looked[k]) = (FIND_W.with(|w| w.head), true);
    let m = words.len().min(64);
    d.found.0[..m].copy_from_slice(&words[..m]);
    d.found.1 = m as u8;
    true
}

/// `path`'s bytes at `off` into `b`: how many came.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn read_at(
    v: &mut AnyVolume<&mut Card>,
    path: &str,
    off: u32,
    b: &mut [u8],
    scratch: &mut [u8],
) -> usize {
    let mut at = 0;
    let want = b.len() as u64;
    let _ = v.read_range(path, u64::from(off), want, scratch, &mut |c| {
        let k = c.len().min(b.len() - at);
        b[at..at + k].copy_from_slice(&c[..k]);
        at += k;
    });
    at
}

/// R1055: the catalog's header, and with it what changed since it was
/// made: looked for once a run.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn catalog(d: &mut Dir, v: &mut AnyVolume<&mut Card>) -> Option<dir::Catalog> {
    if !core::mem::replace(&mut d.cat_looked, true) {
        let mut b = [0u8; 512];
        rp_today::cardread::with(|scratch| {
            let at = read_at(v, dir::CATALOG, 0, &mut b, scratch);
            d.cat = dir::Catalog::read(&b[..at]);
            let Some(c) = d.cat else { return };
            let at = read_at(v, radionew::PATH, 0, &mut b, scratch);
            N.with(News::none, |n| {
                n.head = Changes::read(&b[..at], &c).or_else(|| Changes::none(&c));
                let Some(h) = n.head else { return };
                let mut read = |off: u32, b: &mut [u8]| read_at(v, radionew::PATH, off, b, scratch);
                if !n.ids.load(&h, &mut read) {
                    n.head = Changes::none(&c);
                }
            });
        });
    }
    d.cat
}

/// R1055: what changed since the catalog was made (its file's header and
/// stations, 2 KB), and today's reading of it (2 KB, its news in the
/// answers' room, which is nobody's while the connection is ours).
struct News {
    head: Option<Changes>,
    ids: Ids,
    up: Update,
    over: bool,
    /// Asked again from this moment on (ms).
    next: u64,
}

impl News {
    const fn none() -> Self {
        Self {
            head: None,
            ids: Ids::new(),
            up: Update::new(),
            over: false,
            next: 0,
        }
    }
}

static N: Lent<News> = Lent::new();
/// The changes are asked for once a day, and after a failure not for this
/// long (ms).
const NEWS_DAY: u64 = 24 * 3_600_000;
const NEWS_AGAIN: u64 = 30 * 60_000;

/// R1055: the day's changes read on, as [`pump`] reads a list (nobody
/// waits on them: a failure is only logged, and asked again later).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn pump_news(d: &mut Dir, card: &mut Card, start: u32, now: u64) {
    let f = &mut d.fetch;
    let Some(links) = f.links else {
        let mut url = [0u8; 200];
        let n = radionew::address(usize::from(d.mirror), &mut url);
        if let Some(l) = crate::osradio::fetch(&url[..n]) {
            (f.links, f.began, f.since) = (Some(l), false, now);
            f.reader = Reader::new();
            N.with(News::none, |n| (n.up, n.over) = (Update::new(), false));
        } else if now.saturating_sub(f.since) > BUSY_MS {
            end_news(d, Err("the connection is busy"), now);
        }
        return;
    };
    let mut buf = [0u8; 1024];
    let mut read = 0;
    while read < PASS {
        match crate::osradio::fetched(links, &mut buf) {
            Some((0, Now::Connecting)) if !f.began => {
                if now.saturating_sub(f.since) > PART_MS {
                    d.mirror = (d.mirror + 1) % dir::MIRRORS.len() as u8;
                    return end_news(d, Err("no answer"), now);
                }
                return;
            }
            Some((0, Now::Playing)) => return,
            Some((n, Now::Playing)) => {
                f.began = true;
                read += n;
                if !news_bytes(d.cat, &mut f.reader, &buf[..n], card, start) {
                    return end_news(d, Err("the catalog can't be read"), now);
                }
                let over = N.with(News::none, |n| n.over).unwrap_or(true);
                if over || f.reader.done() {
                    crate::osradio::fetch_done();
                    let kept = keep_news(card, start).ok_or("not kept");
                    return end_news(d, kept, now);
                }
            }
            _ => {
                d.mirror = (d.mirror + 1) % dir::MIRRORS.len() as u8;
                return end_news(d, Err("the answer broke off"), now);
            }
        }
    }
}

/// The changes' reading ended: `Ok` with the file kept.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn end_news(d: &mut Dir, r: Result<Changes, &str>, now: u64) {
    d.on = false;
    crate::osradio::fetch_done();
    N.with(News::none, |n| {
        n.next = now + if r.is_ok() { NEWS_DAY } else { NEWS_AGAIN };
        match r {
            Ok(h) => {
                let _ = rp_logln!(
                    RunLog,
                    "radio: {} stations looked at, {} news since the catalog, {} kept beside it{}, at {now} ms (R1055)",
                    n.up.looked,
                    n.up.news(),
                    h.total,
                    if n.up.full { " (no room for all)" } else { "" }
                );
            }
            Err(why) => {
                let _ = rp_logln!(
                    RunLog,
                    "radio: the stations' changes not read at {now} ms: {why} (R1055)"
                );
            }
        }
    });
    // (a search kept is asked of the new file)
    d.found.1 = 0;
}

/// The changes' next `bytes`: false if the catalog couldn't be read.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn news_bytes(
    cat: Option<dir::Catalog>,
    reader: &mut Reader,
    bytes: &[u8],
    card: &mut Card,
    start: u32,
) -> bool {
    let Some(c) = cat else { return false };
    let Ok(mut v) = AnyVolume::mount(&mut *card, start) else {
        return false;
    };
    crate::osradio::with_body(|room| {
        N.with(News::none, |n| {
            let Some(h) = n.head else { return false };
            let mut ok = !room.is_empty();
            rp_today::cardread::with(|scratch| {
                let mut read =
                    |off: u32, b: &mut [u8]| read_at(&mut v, dir::CATALOG, off, b, scratch);
                reader.feed(bytes, &mut |r| {
                    if ok && !n.over {
                        let next = n.up.station(r, &c, &h, &n.ids, &mut read, room);
                        ok = next != Next::Failed;
                        n.over = next == Next::Over;
                    }
                });
            });
            ok
        })
        .unwrap_or(false)
    })
}

/// The changes' file written whole in this one pass (at most 64 KB) and
/// linked in the old one's place: its header.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn keep_news(card: &mut Card, start: u32) -> Option<Changes> {
    let mut v = AnyVolume::mount(&mut *card, start).ok()?;
    let path = radionew::PATH;
    crate::osradio::with_body(|room| {
        N.with(News::none, |n| {
            let old = n.head?;
            rp_today::cardread::with(|scratch| {
                let mut st = v.stage(path, radionew::ROOM, scratch).ok()?;
                let vol = core::cell::RefCell::new((&mut v, &mut *scratch));
                let (new, len) = n.up.file(
                    &old,
                    &mut |off, b| {
                        let (v, scratch) = &mut *vol.borrow_mut();
                        read_at(v, path, off, b, scratch)
                    },
                    room,
                    &mut |at, b| vol.borrow_mut().0.stage_write(&st, at, b).is_ok(),
                )?;
                st.shorten(len).ok()?;
                v.commit(path, st, scratch).ok()?;
                n.head = Some(new);
                let mut read = |off: u32, b: &mut [u8]| read_at(&mut v, path, off, b, scratch);
                n.ids.load(&new, &mut read).then_some(new)
            })
        })?
    })
}

/// R1055: the offline search's file writer (its sector buffer kept off
/// the stack).
static FIND_W: rt::Global<Writer> = rt::Global::new(Writer::new(false));

/// List `what`'s index off the card, read once a run (and kept as written).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn load(d: &mut Dir, what: What, home: &mut Home<'_>) -> bool {
    let k = what.slot();
    if let Home::Card(card, start) = home
        && !core::mem::replace(&mut d.looked[k], true)
    {
        let mut b = [0u8; dir::HEAD];
        let at = read_head(what, card, *start, &mut b);
        // (none read, or not one: the head stays empty, `Head::new`)
        if !d.heads[k].read_into(&b[..at]) {
            d.heads[k] = Head::new();
        }
        // (the search's words aren't kept on the card: its file is the
        // last search's, asked again when it is another's)
    }
    d.heads[k].total > 0
}

/// List `what`'s file's first bytes into `b`: how many (0: none). Its
/// own frame, the mounted volume's, apart from the 1 KB `b` (the stack
/// rule's 4 KB).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn read_head(what: What, card: &mut Card, start: u32, b: &mut [u8; dir::HEAD]) -> usize {
    let mut at = 0;
    let ok = AnyVolume::mount(&mut *card, start).is_ok_and(|mut v| {
        rp_today::cardread::with(|scratch| {
            v.read_range(what.path(), 0, dir::HEAD as u64, scratch, &mut |c| {
                let k = c.len().min(b.len() - at);
                b[at..at + k].copy_from_slice(&c[..k]);
                at += k;
            })
            .is_ok()
        })
    });
    if ok { at } else { 0 }
}

/// A read of `what` begun (a search's `words`), if there is a way to the
/// directory; else why not, said by the next take.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn start_read(d: &mut Dir, what: What, words: &[u8], short: bool) {
    if !(crate::oswifi::is_on() || crate::osradio::is_docked()) {
        (d.failed, d.failed_at) = (Some(NOT_CONNECTED), what.slot() as u8 + 1);
        return;
    }
    let mut w = [0u8; 64];
    let n = words.len().min(w.len());
    w[..n].copy_from_slice(&words[..n]);
    d.on = true;
    if d.ram && what == What::Find {
        // (written over in place: the last search's is gone)
        d.found.1 = 0;
    }
    let short = short && what != What::Find;
    let f = &mut d.fetch;
    // (the first page's read named the places a moment ago: the whole
    // list's starts from them, never asking for the names again)
    let places = What::List(List::Places);
    let named = what == places && f.what == places && !short && f.short && f.part > 0;
    if !named {
        f.places.fill(([0; 2], [0; 32], 0));
        f.n_places = 0;
    }
    (f.what, f.part, f.tries) = (what, u8::from(named), 0);
    (f.links, f.began, f.since, f.kept) = (None, false, 0, 0);
    f.reader = Reader::new();
    f.writer = Writer::new(matches!(what, What::List(List::Genres | List::Places)));
    f.staged = None;
    f.words = (w, n as u8);
    f.short = short;
}

/// The read ended: `why`, or done (its file linked, its index kept).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn end(d: &mut Dir, why: Option<&'static [u8]>, now: u64) {
    crate::osradio::fetch_done();
    if !core::mem::take(&mut d.on) {
        return;
    }
    let f = &d.fetch;
    let name = f.what.path();
    match why {
        Some(w) => {
            (d.failed, d.failed_at) = (Some(w), f.what.slot() as u8 + 1);
            let _ = rp_logln!(
                RunLog,
                "radio: {name} not read at {now} ms: {}",
                core::str::from_utf8(w).unwrap_or("?")
            );
        }
        None => {
            let k = f.what.slot();
            (d.heads[k], d.looked[k]) = (f.writer.head, true);
            if f.what == What::Find {
                d.found = f.words;
            }
            let _ = rp_logln!(
                RunLog,
                "radio: {name} read from the directory, {} stations{}, at {now} ms (R1020)",
                f.writer.lines(),
                if f.short {
                    " (its first page: the whole list next, R1052)"
                } else {
                    ""
                }
            );
        }
    }
}

/// The read moved on: its file staged, its parts asked for in turn, what
/// came read into lines and written. Called from every take and from the
/// loop's still passes (`step`).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn pump(d: &mut Dir, home: &mut Home<'_>, now: u64) {
    if !d.on {
        return;
    }
    if d.fetch.what == What::News {
        // (only a card's catalog has news: `ahead`)
        return match home {
            Home::Card(card, start) => pump_news(d, card, *start, now),
            Home::Ram(_) => d.on = false,
        };
    }
    if d.fetch.staged.is_none() {
        match space(d.fetch.what, d.fetch.short, home) {
            Ok(s) => (d.fetch.staged, d.fetch.since) = (Some(s), now),
            Err(why) => return end(d, Some(why), now),
        }
    }
    match d.fetch.links {
        Some(links) => take_in(d, home, links, now),
        None => ask_part(d, now),
    }
}

/// Room for `what` in its home, claimed. (Three jobs, three functions: a
/// mounted volume and a read's buffer are over a kilobyte of frame each,
/// the stack rule's 4 KB in one.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn space(what: What, short: bool, home: &mut Home<'_>) -> Result<Space, &'static [u8]> {
    let Home::Card(card, start) = home else {
        return if hold_room() {
            Ok(Space::Ram(ram_slot(what, short)))
        } else {
            Err(b"Not enough memory for the stations: close an app")
        };
    };
    let Ok(mut v) = AnyVolume::mount(&mut **card, *start) else {
        return Err(b"The card can't be read");
    };
    rp_today::cardread::with(|scratch| {
        claimed::claim(&mut v, Of::Radio, what.path(), what.most(), scratch)
    })
    .map(Space::Card)
    .map_err(|_| &b"The card has no room for the stations"[..])
}

/// The next part asked of the directory.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn ask_part(d: &mut Dir, now: u64) {
    let f = &mut d.fetch;
    let mut url = [0u8; 200];
    let place = f
        .places
        .get(usize::from(f.part).wrapping_sub(1))
        .map_or(&[][..], |p| &p.0[..]);
    let n = match f.what {
        What::List(l) => dir::address(l, f.part, usize::from(d.mirror), place, f.short, &mut url),
        What::Find => dir::find_address(
            &f.words.0[..usize::from(f.words.1)],
            usize::from(d.mirror),
            &mut url,
        ),
        What::News => 0,
    };
    if n == 0 {
        return end(d, Some(b"That search is too long"), now);
    }
    match crate::osradio::fetch(&url[..n]) {
        Some(l) => {
            (f.links, f.began, f.since, f.kept) = (Some(l), false, now, 0);
            f.reader = Reader::new();
        }
        // (a station or LegacySync has the connection: the read waits)
        None if now.saturating_sub(f.since) > BUSY_MS => {
            return end(
                d,
                Some(b"A station has the connection: the stations come once it stops"),
                now,
            );
        }
        None => {}
    }
}

/// What came of the part asked for, read into lines and written.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn take_in(d: &mut Dir, home: &mut Home<'_>, links: u32, now: u64) {
    match home {
        Home::Card(card, start) => match AnyVolume::mount(&mut **card, *start) {
            Ok(mut v) => take_to(d, Some(&mut v), links, now),
            Err(_) => end(d, Some(b"The card can't be read"), now),
        },
        Home::Ram(_) => take_to(d, None, links, now),
    }
}

/// [`take_in`] with the card's volume mounted: borrowed, so its two
/// sectors of buffers stay in one frame.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn take_to(d: &mut Dir, mut v: Option<&mut AnyVolume<&mut Card>>, links: u32, now: u64) {
    let f = &mut d.fetch;
    let staged = f.staged.as_ref().copied();
    let mut put = |sector: u32, b: &[u8]| match (&staged, &mut v) {
        (Some(Space::Card(s)), Some(v)) => claimed::piece(v, s, sector, b).is_ok(),
        (Some(Space::Ram(slot)), _) => with_room(|r| listram::write(r, *slot, sector, b)),
        _ => false,
    };
    // (1 KB a read, so the pass's frame keeps under the stack rule's 4 KB)
    let mut buf = [0u8; 1024];
    let mut read = 0;
    let f_short = f.short;
    let (mut full, mut retry) = (false, false);
    while read < PASS {
        match crate::osradio::fetched(links, &mut buf) {
            Some((0, Now::Connecting)) if !f.began => {
                retry = now.saturating_sub(f.since) > PART_MS;
                break;
            }
            Some((0, Now::Playing)) => break,
            Some((n, Now::Playing)) => {
                f.began = true;
                read += n;
                let Fetch {
                    what,
                    part,
                    kept,
                    reader,
                    writer,
                    places,
                    n_places,
                    ..
                } = f;
                let (what, part) = (*what, *part);
                let per = what.per_part();
                // (RAM's room is shared among the parts, the countries'
                // own list the first of the places')
                let share = match (staged, what) {
                    (Some(Space::Ram(slot)), What::List(List::Places)) => {
                        let parts = if f_short {
                            usize::from(dir::SHORT_PLACES)
                        } else {
                            dir::PLACES
                        };
                        Some((slot, usize::from(part).saturating_sub(1), parts))
                    }
                    (Some(Space::Ram(slot)), w) => {
                        Some((slot, usize::from(part), usize::from(w.parts())))
                    }
                    _ => None,
                };
                let name = places
                    .get(usize::from(part).wrapping_sub(1))
                    .map(|p| (p.1, p.2));
                reader.feed(&buf[..n], &mut |r| {
                    if what == What::List(List::Places) && part == 0 {
                        let (cc, c) = (r.get(dir::ISO), dir::country(r.get(dir::NAME)));
                        let k = usize::from(*n_places);
                        if k < dir::PLACES
                            && cc.len() == 2
                            && cc.iter().all(u8::is_ascii_alphabetic)
                            && !c.is_empty()
                        {
                            let m = c.len().min(32);
                            places[k].0.copy_from_slice(cc);
                            places[k].1[..m].copy_from_slice(&c[..m]);
                            places[k].2 = m as u8;
                            *n_places += 1;
                        }
                        return;
                    }
                    if *kept >= per || full {
                        return;
                    }
                    if share.is_some_and(|(s, p, n)| !listram::fits(s, p, n, writer.bytes())) {
                        *kept = per;
                        return;
                    }
                    let kind = match what {
                        What::List(List::Genres) => {
                            Kind::Genre(dir::GENRES[usize::from(part) % dir::GENRES.len()].0)
                        }
                        What::List(List::Places) => Kind::Place(
                            name.as_ref()
                                .map_or(&[][..], |(b, n)| &b[..usize::from(*n)]),
                        ),
                        _ => Kind::Popular,
                    };
                    let mut lb = [0u8; dir::LINE_MAX];
                    if let Some((n, (g0, g1))) = dir::line(r, kind, &mut lb) {
                        if writer.add(&lb[..n], &lb[g0..g1], &mut put) {
                            *kept += 1;
                        } else {
                            full = true;
                        }
                    }
                });
                if full || part_done(f) {
                    break;
                }
            }
            // dropped, refused or let go: a part not begun goes to the
            // next mirror; one begun is read again whole later (its lines
            // are on the card already)
            _ if f.began => {
                return end(
                    d,
                    Some(b"The station directory broke off: touch the dial to try again"),
                    now,
                );
            }
            _ => {
                retry = true;
                break;
            }
        }
    }
    if retry {
        crate::osradio::fetch_done();
        d.mirror = (d.mirror + 1) % dir::MIRRORS.len() as u8;
        let f = &mut d.fetch;
        (f.tries, f.links, f.since) = (f.tries + 1, None, now);
        if usize::from(f.tries) >= dir::MIRRORS.len() {
            return end(
                d,
                Some(b"The station directory didn't answer: touch the dial to try again"),
                now,
            );
        }
        return;
    }
    let f = &mut d.fetch;
    if !full && !part_done(f) {
        return;
    }
    crate::osradio::fetch_done();
    if full {
        return end(d, Some(b"The card couldn't keep the stations"), now);
    }
    if f.what == What::List(List::Places) && f.part == 0 && f.n_places == 0 {
        return end(d, Some(b"The station directory gave no places"), now);
    }
    (f.part, f.links, f.tries, f.since) = (f.part + 1, None, 0, now);
    let last = if f.what == What::List(List::Places) {
        1 + if f.short {
            f.n_places.min(dir::SHORT_PLACES)
        } else {
            f.n_places
        }
    } else {
        f.what.parts()
    };
    if f.part < last {
        return;
    }
    // every part read: the index, the file cut to its length and linked
    let day = if f.short { dir::SHORT_DAY } else { today() };
    let staged = f.staged.take();
    let Some(len) = f.writer.finish(day, &mut put) else {
        return end(d, Some(b"The station directory gave no stations"), now);
    };
    let path = f.what.path();
    let linked = match (staged, v) {
        (Some(Space::Card(mut c)), Some(v)) => {
            c.shorten(len).is_ok()
                && rp_today::cardread::with(|scratch| claimed::link(v, c, path, scratch).is_ok())
        }
        _ => true,
    };
    end(
        d,
        (!linked).then_some(&b"The card couldn't keep the stations"[..]),
        now,
    );
}

/// Whether this part has all it keeps (the answer read to its end, its
/// stations kept, or the places named).
fn part_done(f: &Fetch) -> bool {
    if f.what == What::List(List::Places) && f.part == 0 {
        return f.reader.done() || usize::from(f.n_places) >= dir::PLACES;
    }
    let most = match f.what {
        What::List(l) if f.short => l.short_part(),
        w => w.per_part(),
    };
    f.reader.done() || f.kept >= most
}

/// The installed set's list timed (`RP_TODAY_RADIO_TIME`, a test image
/// only): three pages, then searches, each beside the same one in the card's
/// catalog, one a pass. The log has each one's time.
const TIMED: bool = option_env!("RP_TODAY_RADIO_TIME").is_some();
const TIMES: [&str; 12] = [
    "r=popular",
    "r=genres&at=Jazz",
    "r=places&from=300",
    "radio",
    "kexp",
    "bbc radio",
    "ra",
    "de",
    "fm",
    "jazz",
    "classical",
    "smooth jazz",
];
static TIME_AT: rt::Global<usize> = rt::Global::new(0);

#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn time_one(home: &mut Home<'_>, now: u64) {
    if now < 20_000 {
        return;
    }
    let k = TIME_AT.with(|k| core::mem::replace(k, *k + 1));
    let Some(q) = TIMES.get(k).map(|q| q.as_bytes()) else {
        if k == TIMES.len() {
            let _ = rp_logln!(RunLog, "radio: the lists timed (R1121)");
            crate::osrom::let_go();
        }
        return;
    };
    let ask = dir::list_of(q).map_or(crate::osrom::Ask::Find(q), crate::osrom::Ask::List);
    let n = crate::osradio::with_body(|room| {
        let n = crate::osrom::page(home.set()?, ask, q, room)?;
        // (what a page holds, for the run's judge)
        Some((n, room[..n].iter().filter(|&&c| c == b'\n').count()))
    });
    let _ = rp_logln!(
        RunLog,
        "radio: timed \"{}\": {:?} bytes and lines (R1121)",
        core::str::from_utf8(q).unwrap_or("?"),
        n
    );
    if let Home::Card(card, start) = home
        && dir::list_of(q).is_none()
    {
        D.with(idle, |d| find_local(d, card, *start, q));
    }
}

/// Whether a list is being read, noted after a pass.
fn note_reading() {
    let r = D.with(idle, |d| (d.on && d.fetch.links.is_some(), d.on));
    let (reading, wants) = r.unwrap_or((false, false));
    READING.with(|x| *x = reading);
    WANTS.with(|x| *x = wants);
}

/// R1046: a read under way, between its parts too (the connection let go
/// meanwhile): see [`wants`].
static WANTS: rt::Global<bool> = rt::Global::new(false);

/// R1046 (today-0263's kit again: the list began over the dock, then the
/// organizer opened LegacySync between its parts and held the one
/// connection, "Finding stations..." for good): whether a read wants the
/// connection; the organizer gives way to it.
#[must_use]
pub fn wants() -> bool {
    WANTS.with(|x| *x)
}

/// Music opens LegacySync (Spotify): a list being read ahead, or one no
/// page waits on any more, is let go for it (its file never linked, read
/// again with the radio next open). False: Music itself waits on it now.
/// 2026-12-24, kit 11: 12 refusals while the lists were read ahead one
/// after another.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn give_way(now: u32) -> bool {
    let gone = D.with(idle, |d| {
        if d.on && now.wrapping_sub(d.polled) < 1_000 {
            return false;
        }
        if core::mem::take(&mut d.on) {
            crate::osradio::fetch_done();
            let _ = rp_logln!(
                RunLog,
                "radio: {} let go for LegacySync at {now} ms",
                d.fetch.what.path()
            );
        }
        // (no list read ahead until the radio is opened again)
        d.local = false;
        true
    });
    note_reading();
    gone.unwrap_or(false)
}

/// R1055: the last pass's station was gone (said once a failure).
static GONE: rt::Global<bool> = rt::Global::new(false);

/// The loop's pass while nothing moves: a read under way moved on.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn step(card: Option<(&mut Card, u32)>, now: u64) {
    let home = &mut Home::of(card);
    // R1055: a station gone (its name no more, or its server saying so):
    // the lists read again at once, never on "no network"
    let gone = matches!(
        crate::osradio::now(),
        Now::Failed(rp_today::stream::Why::Lookup | rp_today::stream::Why::Refused(404 | 410))
    );
    if TIMED {
        time_one(home, now);
    } else if !local() {
        crate::osrom::let_go();
    }
    let fresh_gone = GONE.with(|g| !core::mem::replace(g, gone) && gone);
    D.with(idle, |d| {
        at_home(d, home);
        let day = today() + 1;
        if fresh_gone && !d.ram && d.gone_day != day {
            // (once a day: today-0271, every station gone since sent all
            // three lists, about 50 parts, to be read again, and Spotify
            // had no turn on the connection)
            d.gone_day = day;
            for h in &mut d.heads[..3] {
                h.day = 0;
            }
            d.failed = None;
            let _ = rp_logln!(
                RunLog,
                "radio: a station has closed or moved at {now} ms: its lists read again (R1055)"
            );
        }
        if d.on {
            rp_hal_x51v::cardsink::settle_sd();
            pump(d, home, now);
        } else if d.local && d.failed.is_none() && !crate::osradio::active() {
            ahead(d, home, now);
        }
    });
    note_reading();
}

/// R1046 (today-0264: a station played, then Genres said for good): with
/// the radio open and no station on the connection, the three lists not
/// yet kept today are read ahead, one at a time, so a list picked while a
/// station plays is the card's.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn ahead(d: &mut Dir, home: &mut Home<'_>, now: u64) {
    let t = today();
    for l in [List::Popular, List::Genres, List::Places] {
        let what = What::List(l);
        rp_hal_x51v::cardsink::settle_sd();
        let has = load(d, what, home);
        let day = d.heads[what.slot()].day;
        let fresh = has && day != dir::SHORT_DAY && (d.ram || t == 0 || day + 1 > t);
        if !fresh {
            start_read(d, what, &[], !has);
            return;
        }
    }
    // R1055: then, once a day, what changed since the catalog was made
    if N.with(News::none, |n| now < n.next).unwrap_or(true) {
        return;
    }
    if !(crate::oswifi::is_on() || crate::osradio::is_docked()) {
        return;
    }
    let Home::Card(card, start) = home else {
        return;
    };
    let Ok(mut v) = AnyVolume::mount(&mut **card, *start) else {
        return;
    };
    let there =
        catalog(d, &mut v).is_some() && N.with(News::none, |n| n.head.is_some()).unwrap_or(false);
    if there {
        start_read(d, What::News, &[], false);
        d.fetch.since = now;
    } else {
        N.with(News::none, |n| n.next = now + NEWS_DAY);
    }
}
