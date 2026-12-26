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
}

impl What {
    const fn slot(self) -> usize {
        match self {
            Self::List(List::Popular) => 0,
            Self::List(List::Genres) => 1,
            Self::List(List::Places) => 2,
            Self::Find => 3,
        }
    }
    const fn path(self) -> &'static str {
        match self {
            Self::List(l) => l.path(),
            Self::Find => FOUND_PATH,
        }
    }
    const fn parts(self) -> u8 {
        match self {
            Self::List(l) => l.parts(),
            Self::Find => 1,
        }
    }
    const fn per_part(self) -> usize {
        match self {
            Self::List(l) => l.per_part(),
            Self::Find => dir::FOUND,
        }
    }
    const fn most(self) -> usize {
        match self {
            Self::List(l) => l.most(),
            Self::Find => dir::HEAD + dir::LINE_MAX * dir::FOUND,
        }
    }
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
    staged: Option<rp_today::claimed::Claim>,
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
};

/// The directory's state, used with interrupts on (its passes read the
/// card and the Wi-Fi: [`Lent`]).
static D: Lent<Dir> = Lent::new();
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
        let Some((card, start)) = card else {
            return why(out, b"No card: the stations are kept on it");
        };
        rp_hal_x51v::cardsink::settle_sd();
        pump(d, card, start, now);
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
        if what == What::Find && &d.found.0[..usize::from(d.found.1)] != words {
            find_local(d, card, start, words);
        }
        let has = load(d, what, card, start);
        let fresh =
            has && {
                let (t, h) = (today(), &d.heads[what.slot()]);
                h.day != dir::SHORT_DAY && (t == 0 || h.day + 1 > t)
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
                Some(said) if usize::from(at) == what.slot() + 1 && !has => {
                    return why(out, said);
                }
                _ => start_read(d, what, words, !has),
            }
        }
        if !has || !(fresh || what != What::Find) {
            d.polled = now as u32;
            return None;
        }
        // (stale, the list kept is shown while the new one is read)
        let (len_at, body) = out.split_at_mut(4);
        let n = answer(d, what, q, words, card, start, body)?;
        let from = from.min(n);
        body.copy_within(from..n, 0);
        len_at.copy_from_slice(&(n as u32).to_le_bytes());
        Some(Ok(4 + n - from))
    });
    note_reading();
    r.flatten()
}

/// The answer to `q` from list `what`'s file (index `h`) into `out`: its
/// length, `None` if the card couldn't give it.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn answer(
    d: &Dir,
    what: What,
    q: &[u8],
    words: &[u8],
    card: &mut Card,
    start: u32,
    out: &mut [u8],
) -> Option<usize> {
    let mut v = AnyVolume::mount(&mut *card, start).ok()?;
    let (path, h) = (what.path(), &d.heads[what.slot()]);
    rp_today::cardread::with(|scratch| {
        let mut read = |off: u32, b: &mut [u8]| {
            let mut at = 0;
            let _ = v.read_range(path, u64::from(off), b.len() as u64, scratch, &mut |c| {
                let k = c.len().min(b.len() - at);
                b[at..at + k].copy_from_slice(&c[..k]);
                at += k;
            });
            at
        };
        match what {
            What::List(_) => dir::page(h, q, &mut read, out).ok(),
            What::Find => {
                let places = Some(&d.heads[2]).filter(|h| h.total > 0);
                let k = dir::found_page(h, words, q, &mut read, places, out);
                (k > 0).then_some(k)
            }
        }
    })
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
    if !core::mem::replace(&mut d.cat_looked, true) {
        let mut b = [0u8; 512];
        let mut at = 0;
        let _ = rp_today::cardread::with(|scratch| {
            v.read_range(dir::CATALOG, 0, 512, scratch, &mut |c| {
                let k = c.len().min(512 - at);
                b[at..at + k].copy_from_slice(&c[..k]);
                at += k;
            })
        });
        d.cat = dir::Catalog::read(&b[..at]);
    }
    let Some(c) = d.cat else {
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
            let mut at = 0;
            let (v, scratch) = &mut *vol.borrow_mut();
            let _ = v.read_range(
                dir::CATALOG,
                u64::from(off),
                b.len() as u64,
                scratch,
                &mut |ch| {
                    let k = ch.len().min(b.len() - at);
                    b[at..at + k].copy_from_slice(&ch[..k]);
                    at += k;
                },
            );
            at
        };
        dir::search(&c, words, &mut read, &mut |line| {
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
        })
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

/// R1055: the offline search's file writer (its sector buffer kept off
/// the stack).
static FIND_W: rt::Global<Writer> = rt::Global::new(Writer::new(false));

/// List `what`'s index off the card, read once a run (and kept as written).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn load(d: &mut Dir, what: What, card: &mut Card, start: u32) -> bool {
    let k = what.slot();
    if !core::mem::replace(&mut d.looked[k], true) {
        let mut b = [0u8; dir::HEAD];
        let at = read_head(what, card, start, &mut b);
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
    d.fetch = Fetch {
        what,
        part: 0,
        tries: 0,
        links: None,
        began: false,
        since: 0,
        kept: 0,
        reader: Reader::new(),
        writer: Writer::new(matches!(what, What::List(List::Genres | List::Places))),
        staged: None,
        places: [([0; 2], [0; 32], 0); dir::PLACES],
        n_places: 0,
        words: (w, n as u8),
        short: short && what != What::Find,
    };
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
fn pump(d: &mut Dir, card: &mut Card, start: u32, now: u64) {
    if !d.on {
        return;
    }
    let f = &mut d.fetch;
    let Ok(mut v) = AnyVolume::mount(&mut *card, start) else {
        return end(d, Some(b"The card can't be read"), now);
    };
    if f.staged.is_none() {
        let st = rp_today::cardread::with(|scratch| {
            // (its space its own from here on: a read takes minutes, and
            // other files are put on the card meanwhile, R1162)
            rp_today::claimed::claim(
                &mut v,
                rp_today::claimed::Of::Radio,
                f.what.path(),
                f.what.most(),
                scratch,
            )
        });
        match st {
            Ok(s) => (f.staged, f.since) = (Some(s), now),
            Err(_) => return end(d, Some(b"The card has no room for the stations"), now),
        }
    }
    let Some(links) = f.links else {
        let mut url = [0u8; 200];
        let place = f
            .places
            .get(usize::from(f.part).wrapping_sub(1))
            .map_or(&[][..], |p| &p.0[..]);
        let n = match f.what {
            What::List(l) => {
                dir::address(l, f.part, usize::from(d.mirror), place, f.short, &mut url)
            }
            What::Find => dir::find_address(
                &f.words.0[..usize::from(f.words.1)],
                usize::from(d.mirror),
                &mut url,
            ),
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
        return;
    };
    let staged = f.staged.as_ref().copied();
    let mut put = |sector: u32, b: &[u8]| {
        staged
            .as_ref()
            .is_some_and(|s| rp_today::claimed::piece(&mut v, s, sector, b).is_ok())
    };
    // (1 KB a read, so the pass's frame keeps under the stack rule's 4 KB)
    let mut buf = [0u8; 1024];
    let mut read = 0;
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
    let len = f.writer.finish(day, &mut |sector, b| {
        staged
            .as_ref()
            .is_some_and(|s| rp_today::claimed::piece(&mut v, s, sector, b).is_ok())
    });
    let (Some(len), Some(mut s)) = (len, staged) else {
        return end(d, Some(b"The station directory gave no stations"), now);
    };
    let path = f.what.path();
    let linked = s.shorten(len).is_ok()
        && rp_today::cardread::with(|scratch| {
            rp_today::claimed::link(&mut v, s, path, scratch).is_ok()
        });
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
/// The owner, 2026-12-24, kit 11: "spotify wouldnt connect to the internet
/// even though it was in the dock": 12 refusals while the lists were read
/// ahead one after another.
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
pub fn step(card: &mut Card, start: u32, now: u64) {
    // R1055: a station gone (its name no more, or its server saying so):
    // the lists read again at once, never on "no network"
    let gone = matches!(
        crate::osradio::now(),
        Now::Failed(rp_today::stream::Why::Lookup | rp_today::stream::Why::Refused(404 | 410))
    );
    let fresh_gone = GONE.with(|g| !core::mem::replace(g, gone) && gone);
    D.with(idle, |d| {
        let day = today() + 1;
        if fresh_gone && d.gone_day != day {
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
            pump(d, card, start, now);
        } else if d.local && d.failed.is_none() && !crate::osradio::active() {
            ahead(d, card, start);
        }
    });
    note_reading();
}

/// R1046 (today-0264: a station played, then Genres said "A station has
/// the connection" for good): with the radio open and no station on the
/// connection, the three lists not yet kept today are read ahead, one at a
/// time, so a list picked while a station plays is the card's.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn ahead(d: &mut Dir, card: &mut Card, start: u32) {
    let t = today();
    for l in [List::Popular, List::Genres, List::Places] {
        let what = What::List(l);
        rp_hal_x51v::cardsink::settle_sd();
        let has = load(d, what, card, start);
        let day = d.heads[what.slot()].day;
        let fresh = has && day != dir::SHORT_DAY && (t == 0 || day + 1 > t);
        if !fresh {
            start_read(d, what, &[], !has);
            return;
        }
    }
}
