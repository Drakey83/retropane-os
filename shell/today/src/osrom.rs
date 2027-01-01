//! R1121: the whole station list in the installed set, read by the X51v
//! (the file and its reader: [`rp_player::radiorom`], host-tested): the
//! radio's lists and its search answered at once with no network and no
//! card. The set is the card's folder until the install (R1124), as every
//! program is read from it; nothing here asks whether a card is in.
//!
//! Rule 0. A phone's tuner keeps nothing and asks its server for each word
//! typed; ours has every station with it, in 3.7 MB, and holds 56 KB of RAM
//! only while the radio is open (the table the stations are unpacked by,
//! and a bit for each station), the kernel's the rest of the time.

use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_kernel_os::PoolLoan;
use rp_player::radiodir::List;
use rp_player::radiorom::{BUF, HEAD, Head, Kept, MAP, PATH, PIECES, Room, WORDS};
use rp_today::program::FilePlace;

use crate::image::Card;
use crate::lent::Lent;

/// The RAM's words, whole pages.
pub const PAGES: usize = WORDS.next_multiple_of(1024);

struct Rom {
    head: Option<Head>,
    looked: bool,
    place: FilePlace,
    /// What the room's shared parts hold.
    kept: Kept,
    /// The table is in the room.
    table: bool,
    /// The words the marks in the room are for, and how many they are.
    words: ([u8; 64], u8),
    total: u32,
}

const NONE: Rom = Rom {
    head: None,
    looked: false,
    place: FilePlace::new(),
    kept: Kept::new(),
    table: false,
    words: ([0; 64], 0),
    total: 0,
};

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Rom>();
/// Used with interrupts on: its passes read the set.
static ROM: Lent<Rom> = Lent::new();

enum Ram {
    None,
    Lent(PoolLoan),
    Held(&'static mut [u32]),
}

static RAM: rt::Global<Ram> = rt::Global::new(Ram::None);

fn none() -> Rom {
    NONE
}

/// The RAM ([`PAGES`] words, whole pages), lent to the kernel until the
/// radio is open.
pub fn give(words: &'static mut [u32]) {
    let lent = rp_kernel_os::pool_loan(words);
    if let Err(why) = &lent {
        let _ = rp_logln!(RunLog, "radio: the station list's room refused: {why}");
    }
    RAM.with(|r| *r = lent.map_or(Ram::None, Ram::Lent));
}

/// The radio is shut: the RAM the kernel's again.
pub fn let_go() {
    match RAM.with(|r| core::mem::replace(r, Ram::None)) {
        Ram::Held(w) => {
            ROM.with(none, |m| *m = NONE);
            give(w);
        }
        other => RAM.with(|r| *r = other),
    }
}

/// `f` with the RAM, taken back from the kernel first if it has it; `None`
/// while memory is short.
fn with_ram<T>(f: impl FnOnce(&mut [u32]) -> Option<T>) -> Option<T> {
    let w = match RAM.with(|r| core::mem::replace(r, Ram::None)) {
        Ram::Held(w) => w,
        Ram::Lent(l) => match rp_kernel_os::pool_reclaim(l) {
            Ok(w) => w,
            Err(l) => {
                RAM.with(|r| *r = Ram::Lent(l));
                return None;
            }
        },
        Ram::None => return None,
    };
    let t = f(w);
    RAM.with(|r| *r = Ram::Held(w));
    t
}

/// What is asked of it.
#[derive(Clone, Copy)]
pub enum Ask<'a> {
    /// A page of a list.
    List(List),
    /// A page of these words' stations.
    Find(&'a [u8]),
}

/// The page `query` asks for, into `out`: its length; `None`: no such file
/// in the set, memory short, or nothing found.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn page(
    (card, start): (&mut Card, u32),
    ask: Ask<'_>,
    query: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    ROM.with(none, |m| {
        if m.looked && m.head.is_none() {
            return None;
        }
        // (looked for once, then each read is straight off the set)
        let mut place = m.place;
        let mut read =
            |off: u32, b: &mut [u8]| place.read(&mut *card, start, 0, PATH, u64::from(off), b);
        let n = head(m, &mut read)
            .and_then(|h| with_ram(|w| answer(m, &h, w, ask, query, &mut read, out)));
        m.place = place;
        n
    })
    .flatten()
}

/// The file's header, read once each time the radio opens.
#[inline(never)]
fn head(m: &mut Rom, read: &mut dyn FnMut(u32, &mut [u8]) -> usize) -> Option<Head> {
    if !core::mem::replace(&mut m.looked, true) {
        let mut b = [0u8; HEAD];
        let n = read(0, &mut b);
        m.head = Head::read(&b[..n]);
        if let Some(h) = &m.head {
            let _ = rp_logln!(
                RunLog,
                "radio: {} stations in the installed set (R1121)",
                h.total
            );
        }
    }
    m.head
}

#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn answer(
    m: &mut Rom,
    h: &Head,
    w: &mut [u32],
    ask: Ask<'_>,
    query: &[u8],
    read: &mut dyn FnMut(u32, &mut [u8]) -> usize,
    out: &mut [u8],
) -> Option<usize> {
    let (table, w) = w.split_first_chunk_mut::<PIECES>()?;
    let (hits, w) = w.split_first_chunk_mut::<MAP>()?;
    let (word, w) = w.split_first_chunk_mut::<MAP>()?;
    let buf = rp_hal_mem::words_as_bytes_mut(w).first_chunk_mut::<BUF>()?;
    let mut room = Room {
        hits,
        word,
        buf,
        kept: m.kept,
    };
    let t0 = rt::ticks();
    let us = |t: u32| rt::ticks().wrapping_sub(t) / 13 * 4;
    if !m.table {
        m.table = h.table(table, read);
        let _ = rp_logln!(
            RunLog,
            "radio: the list's table read in {} us (R1121)",
            us(t0)
        );
        if !m.table {
            return None;
        }
    }
    let t1 = rt::ticks();
    let n = match ask {
        Ask::List(l) => h.page(table, l, query, &mut room, read, out).ok(),
        Ask::Find(words) => {
            let k = words.len().min(m.words.0.len());
            if m.words.0[..usize::from(m.words.1)] != words[..k] || k == 0 {
                // (forgotten first: a search broken off leaves marks of no words)
                m.words.1 = 0;
                let found = h.search(words, &mut room, read);
                m.kept = room.kept;
                m.total = found?;
                m.words.0[..k].copy_from_slice(&words[..k]);
                m.words.1 = k as u8;
                let _ = rp_logln!(
                    RunLog,
                    "radio: \"{}\" searched in the installed set: {} stations in {} us (R1121)",
                    core::str::from_utf8(words).unwrap_or("?"),
                    m.total,
                    us(t1)
                );
            }
            if m.total == 0 {
                return None;
            }
            Some(h.found_page(table, (&mut room, m.total), (words, query), read, out))
        }
    };
    m.kept = room.kept;
    let n = n?;
    let _ = rp_logln!(
        RunLog,
        "radio: a page from the installed set, {n} bytes in {} us in all (R1121)",
        us(t0)
    );
    (n > 0).then_some(n)
}
