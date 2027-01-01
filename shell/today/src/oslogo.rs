//! A station's logo found and made into its sleeve by the X51v itself
//! (R1050), with no LegacySync: Music asks `ask cover logo:<id>` for the
//! station tuned, or for one whose song has no cover; the directory's entry
//! names the logo's address, the file is read over the side connection
//! beside the station, and [`rp_player::logo`] makes the sleeve a few
//! milliseconds a pass. Music keeps the finished picture on the card
//! (`CARDARTPUT`), so a station's logo is fetched and made once.
//!
//! Rule 0. A phone's app keeps a picture library's memory for its whole
//! life. The 234 KB this takes are the startup globe's room, idle from the
//! moment Today shows to the way out (`image::splash::Room`), borrowed for
//! the second or two a logo needs, card or no card; nothing is set aside for
//! it but the decoder's 7 KB. The sleeve made (about 8 KB) waits for Music in the side
//! connection's own answer room.

use crate::lent::Lent;
use core::mem::MaybeUninit;
use rp_hal_x51v::devices::RunLog;
use rp_player::logo::{self, FILE, Maker, ROOM};
use rp_today::stream::Now;

/// The room borrowed.
pub const BYTES: usize = FILE + ROOM;

/// An answer awaited before it is given up.
const WAIT_MS: u64 = 10_000;
/// The side connection waited for while another read has it.
const BUSY_MS: u64 = 10_000;
/// The entry's answer kept to read (about 1.5 KB).
const ENTRY_MAX: usize = 6 * 1024;

const NO_LOGO: &[u8] = b"the directory names no logo for it";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// The directory's entry asked for (its mirror); then the file.
    Entry(u8),
    /// The file's address known: the room asked for ([`wants_room`]).
    Room,
    File,
    /// The file in, its length: the sleeve being made.
    Make(usize),
    /// The sleeve in the side's room, its length, and being laid out for
    /// the Radio widget down to this row.
    Lay(usize, usize),
    /// The sleeve in the side's room, its length.
    Ready(usize),
    Failed(&'static [u8]),
}

struct Logo {
    stage: Stage,
    links: Option<u32>,
    since: u64,
    got: usize,
    url: [u8; 240],
    url_n: usize,
    /// The station's id in the directory.
    id: [u8; 36],
    /// The globe's room, while a file is read and its sleeve made (after
    /// it, until [`room_back`]).
    room: Option<&'static mut [u8]>,
    /// To be said in the log.
    said: bool,
    /// The Radio widget wants it laid out ([`shown`]): its room is kept
    /// until then.
    wide: bool,
}

fn idle() -> Logo {
    Logo {
        stage: Stage::Idle,
        links: None,
        since: 0,
        got: 0,
        url: [0; 240],
        url_n: 0,
        id: [0; 36],
        room: None,
        said: false,
        wide: false,
    }
}

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Logo>() + crate::lent::needs::<Maker>();
static F: Lent<Logo> = Lent::new();
static M: Lent<Maker> = Lent::new();

/// The last stations with no logo to be had, each by its id's hash, as
/// `ossong`'s songs: never looked for twice. A connection's failure isn't
/// one of them.
static MISSED: rp_hal_pxa27x::rt::Global<([u32; 32], u8)> =
    rp_hal_pxa27x::rt::Global::new(([0; 32], 0));

impl Logo {
    /// Its connection let go of.
    fn let_go(&mut self) {
        if self.links.take().is_some() {
            crate::osradio::side_done();
        }
    }

    /// No sleeve, for `why`; `for_good`: not to be looked for again.
    fn fail(&mut self, why: &'static [u8], for_good: bool) {
        self.let_go();
        (self.stage, self.said) = (Stage::Failed(why), true);
        if for_good {
            let h = crate::ossong::named(&self.id);
            MISSED.with(|m| {
                m.0[usize::from(m.1) % 32] = h;
                m.1 = (m.1 + 1) % 32;
            });
        }
    }

    /// The directory's entry asked of `mirror`.
    fn entry(&mut self, mirror: u8, now: u64) {
        self.url_n = logo::entry(&self.id, usize::from(mirror), &mut self.url);
        (self.stage, self.since) = (Stage::Entry(mirror), now);
    }
}

/// Whether a logo is being read (the Wi-Fi kept awake for it).
#[must_use]
pub fn fetching() -> bool {
    F.with(idle, |f| matches!(f.stage, Stage::Entry(_) | Stage::File))
        .unwrap_or(false)
}

/// The side's room is another's now: what was under way is let go.
pub fn forget() {
    let _ = F.with(idle, |f| {
        f.let_go();
        (f.stage, f.wide) = (Stage::Idle, false);
    });
}

/// The Radio widget's ask for station `id`'s sleeve laid out: `use_it` has
/// it ([`logo::LAID`] bytes) once it is; `None` until then. The first ask
/// begins it, once no song's cover is on its way.
///
/// # Errors
/// Why there is none.
pub fn shown<T>(
    id: &[u8; 36],
    first: bool,
    now: u64,
    use_it: impl FnOnce(&[u8]) -> T,
) -> Result<Option<T>, &'static [u8]> {
    enum Is {
        Begin,
        Coming,
        No(&'static [u8]),
        In(&'static mut [u8]),
    }
    let is = F.with(idle, |f| {
        let its = f.id == *id;
        match f.stage {
            Stage::Failed(why) if its && !first => Is::No(why),
            Stage::Ready(_) if its && f.wide => {
                f.wide = false;
                f.room.take().map_or(Is::Begin, Is::In)
            }
            Stage::Entry(_) | Stage::Room | Stage::File | Stage::Make(_) | Stage::Lay(..) => {
                // (another's is let finish: Music takes it)
                f.wide |= its;
                Is::Coming
            }
            // (Music's own, just made: taken first)
            Stage::Ready(_) if !f.wide && now.saturating_sub(f.since) < 5_000 => Is::Coming,
            // (one made for Music alone was not laid out: made again)
            _ => {
                f.stage = Stage::Idle;
                Is::Begin
            }
        }
    });
    match is {
        Some(Is::In(room)) => {
            let r = use_it(&room[..logo::LAID]);
            let _ = F.with(idle, |f| f.room = Some(room));
            Ok(Some(r))
        }
        Some(Is::No(why)) => Err(why),
        Some(Is::Begin) if !crate::ossong::busy(now) => {
            if !ask(id, now) {
                return Err(b"no network");
            }
            let _ = F.with(idle, |f| f.wide = true);
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// Music's ask for station `id`'s sleeve, in place of any before. `false`:
/// no id of the directory's, or no connection to read it over.
pub fn ask(id: &[u8], now: u64) -> bool {
    let Some(id) = id.as_array::<36>() else {
        return false;
    };
    if !(crate::oswifi::is_on() || crate::osradio::is_docked()) {
        return false;
    }
    F.with(idle, |f| {
        // (the same station's, in or on its way: kept, as a song's: R1060)
        if f.id == *id && !matches!(f.stage, Stage::Idle | Stage::Failed(_)) {
            return true;
        }
        crate::ossong::forget();
        f.let_go();
        f.id = *id;
        let h = crate::ossong::named(id);
        if MISSED.with(|m| m.0.contains(&h)) {
            // (its line is in the log already)
            (f.stage, f.said) = (Stage::Failed(NO_LOGO), false);
            return true;
        }
        f.entry(0, now);
        f.url_n > 0
    })
    .unwrap_or(false)
}

/// The sleeve asked for, once it is made; as `ossong::take`.
pub fn take(from: usize, out: &mut [u8]) -> Option<Result<usize, usize>> {
    let why: &[u8] = match F.with(idle, |f| f.stage)? {
        Stage::Ready(n) => return crate::ossong::piece(n, from, out),
        Stage::Failed(why) => why,
        Stage::Idle => b"no logo asked for",
        Stage::Entry(_) | Stage::Room | Stage::File | Stage::Make(_) | Stage::Lay(..) => {
            return None;
        }
    };
    let k = why.len().min(out.len());
    out[..k].copy_from_slice(&why[..k]);
    Some(Err(k))
}

/// Whether the room is wanted now.
pub fn wants_room() -> bool {
    F.with(idle, |f| f.stage == Stage::Room && f.room.is_none())
        .unwrap_or(false)
}

/// The room, or none to spare: the file is read into it.
pub fn give_room(words: Option<&'static mut [u32]>) {
    let _ = F.with(idle, |f| {
        f.room = words.map(rp_hal_mem::words_as_bytes_mut);
        if f.room.is_some() {
            f.stage = Stage::File;
        } else {
            f.fail(b"no memory to spare for its logo", false);
        }
    });
}

/// The room again, once nothing is made in it.
pub fn room_back() -> Option<&'static mut [u32]> {
    F.with(idle, |f| {
        let used = matches!(
            f.stage,
            Stage::Room | Stage::File | Stage::Make(_) | Stage::Lay(..)
        ) || (f.wide && matches!(f.stage, Stage::Ready(_)));
        f.room.take_if(|_| !used)
    })
    .flatten()
    .and_then(rp_hal_mem::bytes_as_words_mut)
}

fn maker(at: &'static mut MaybeUninit<Maker>) -> &'static mut Maker {
    Maker::make(at)
}

/// What came of the read under way into `to` (its first `got` bytes are in).
enum Came {
    More,
    Ended,
    Late,
    Full,
}

fn read(f: &mut Logo, links: u32, now: u64) -> Came {
    for _ in 0..16 {
        let got = f.got;
        let mut one = |to: &mut [u8]| {
            if to.is_empty() {
                return Err(Came::Full);
            }
            match crate::osradio::side_fetched(links, to) {
                Some((0, Now::Connecting | Now::Playing)) => Err(Came::More),
                Some((n, Now::Playing)) => Ok(n),
                // the answer ended (its connection closed), refused or let go
                _ => Err(Came::Ended),
            }
        };
        let r = match f.room.as_deref_mut() {
            Some(r) => one(&mut r[got..FILE]),
            None => crate::osradio::with_side_body(|b| {
                let end = b.len().min(ENTRY_MAX);
                one(b.get_mut(got..end).unwrap_or(&mut []))
            }),
        };
        match r {
            Ok(n) => f.got += n,
            Err(Came::More) if now.saturating_sub(f.since) > WAIT_MS => return Came::Late,
            Err(c) => return c,
        }
    }
    Came::More
}

/// The finder's pass in the loop.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn step(now: u64) {
    let said = F.with(idle, |f| {
        match f.stage {
            Stage::Entry(_) | Stage::File => reading(f, now),
            Stage::Make(n) => making(f, n, now),
            Stage::Lay(n, y) => laying(f, n, y),
            // (its widget went away before it was taken)
            Stage::Ready(_) if f.wide && now.saturating_sub(f.since) > WAIT_MS => f.wide = false,
            _ => {}
        }
        core::mem::take(&mut f.said).then_some(f.stage)
    });
    match said.flatten() {
        Some(Stage::Ready(n)) => {
            let _ = rp_logln!(
                RunLog,
                "radio: a station's logo made its sleeve, {n} bytes, at {now} ms (R1050)"
            );
        }
        Some(Stage::Failed(w)) => {
            let _ = rp_logln!(
                RunLog,
                "radio: no logo at {now} ms: {} (R1050)",
                core::str::from_utf8(w).unwrap_or("?")
            );
        }
        _ => {}
    }
}

fn reading(f: &mut Logo, now: u64) {
    let Some(links) = f.links else {
        match crate::osradio::side_fetch(&f.url[..f.url_n]) {
            Some(l) => (f.links, f.since, f.got) = (Some(l), now, 0),
            // (or it is an https address, and the station holds the one
            // secure line)
            None if now.saturating_sub(f.since) > BUSY_MS => {
                f.fail(b"the side connection stayed busy", false);
            }
            None => {}
        }
        return;
    };
    let came = read(f, links, now);
    if matches!(came, Came::More) {
        return;
    }
    crate::osradio::side_done();
    f.links = None;
    let got = f.got;
    match (f.stage, came) {
        (Stage::File, Came::Ended) if got > 0 => {
            let _ = M.with_in(maker, Maker::restart);
            f.stage = Stage::Make(got);
        }
        (Stage::File, Came::Ended) => f.fail(b"its logo isn't there", true),
        (Stage::File, Came::Full) => f.fail(b"its logo is too big", true),
        (Stage::Entry(_), Came::Ended | Came::Full) if got > 0 => {
            let mut url = [0u8; 240];
            let n = crate::osradio::with_side_body(|b| logo::address(&b[..got], &mut url));
            if n == 0 {
                return f.fail(NO_LOGO, true);
            }
            (f.url, f.url_n, f.stage, f.since) = (url, n, Stage::Room, now);
            if f.room.is_some() {
                // (one before it was let go of this pass: its room still here)
                f.stage = Stage::File;
            }
        }
        // (the directory's next mirror, once)
        (Stage::Entry(0), _) => f.entry(1, now),
        _ => f.fail(b"its logo didn't come", false),
    }
}

/// Rows laid out a pass: about as long as a step of its making.
const ROWS: usize = 8;

fn laying(f: &mut Logo, n: usize, y: usize) {
    let laid = f.room.as_deref_mut().is_some_and(|r| {
        let (file, room) = r.split_at_mut(FILE);
        M.with_in(maker, |m| m.lay(room, y, ROWS, file))
            .unwrap_or(false)
    });
    f.wide &= laid;
    f.stage = if laid && y + ROWS < logo::SIDE {
        Stage::Lay(n, y + ROWS)
    } else {
        f.said = true;
        Stage::Ready(n)
    };
}

fn making(f: &mut Logo, n: usize, now: u64) {
    let Some((file, room)) = f.room.as_deref_mut().map(|r| r.split_at_mut(FILE)) else {
        return f.fail(b"no memory to spare for its logo", false);
    };
    let Some(Some(done)) = M.with_in(maker, |m| m.step(file, n, room)) else {
        return;
    };
    match done {
        Ok(len) => {
            let kept = crate::osradio::with_side_body(|b| {
                b.get_mut(..len)
                    .map(|b| b.copy_from_slice(&file[..len]))
                    .is_some()
            });
            if kept {
                f.let_go();
                f.since = now;
                (f.stage, f.said) = if f.wide {
                    (Stage::Lay(len, 0), false)
                } else {
                    (Stage::Ready(len), true)
                };
            } else {
                f.fail(b"its sleeve is too big", true);
            }
        }
        Err(why) => f.fail(why, true),
    }
}
