//! The programs on both cards for the Games card (R682), kept by
//! [`rp_today::programs`]: looked for a few folders a question while the
//! page is up, once a start; what a card held goes from the list with it.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::system::{GAME_FOLDERS, GAMES};
use rp_today::programs::{Found, PATH};

/// The folders still to be looked in, and what is found: some 1,500 folder
/// names and 500 programs (the card's 124 programs take 9 KB).
const ROOM: usize = 32 * 1024;
const ROWS: usize = 32 * 1024;
/// The time a question looks in folders: another is begun only within it.
const LOOK_TICKS: u32 = 8 * 3250;
/// Their words of the pool.
pub(super) const WORDS: usize = (ROOM + ROWS) / 4;
/// A program's icon as the page shows it, and as it is kept (ADR-0044).
const ICON: usize = rp_today::coverart::ICON as usize;

/// The answer for a program with none.
const NO_ICON: &str = "no icon of its own";

static FOUND: rt::Global<Option<Found<'static>>> = rt::Global::new(None);

/// The list's memory, once at the start.
pub(super) fn give(words: &'static mut [u32]) {
    let (room, rows) = rp_hal_mem::words_as_bytes_mut(words).split_at_mut(ROOM);
    FOUND.with(|f| *f = Some(Found::new(room, rows)));
}

/// A card out of its slot (0 the SD card's, 1 the CF card's), or the same
/// one back in it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn card_moved(card: u8, back: bool) {
    FOUND.with(|f| {
        if let Some(f) = f {
            if back {
                f.come(card);
            } else {
                f.gone(card);
            }
        }
    });
}

/// Whether `what` is one of this list's questions.
pub(super) fn asks(what: &[u8]) -> bool {
    matches!(
        what,
        b"CARDGAMES" | b"CARDGAMESON" | b"CARDGAMEICON" | b"CARDGAMESNEW"
    )
}

/// `CARDGAMES "from card word"`: a few folders more looked in, then the
/// programs from the `from`th on ([`Found::page`]). `CARDGAMESON "=number
/// number"`: those on the page already ([`Found::on_page`]). `CARDGAMEICON "number"`: that
/// program's own icon, 48 px of ARGB words. `CARDGAMESNEW "from"`: a few
/// programs more told apart, then the games ([`Found::games`]).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn asked(
    (what, words): (&[u8], &[u8]),
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
    out: &mut [u8],
    scratch: &mut [u8],
) -> Result<usize, &'static str> {
    let word = core::str::from_utf8(words).map_err(|_| "not an ask")?;
    rp_hal_x51v::cardsink::settle_sd();
    if cf.is_none() {
        *cf = take_cf_card();
    }
    FOUND.with(|found| {
        let found = found.as_mut().ok_or("no list")?;
        if what == b"CARDGAMES" {
            let mut w = word.splitn(3, ' ');
            let mut number = || w.next().and_then(|w| w.parse::<usize>().ok());
            let (Some(from), Some(only)) = (number(), number()) else {
                return Err("not an ask");
            };
            let typed = w.next().unwrap_or("").as_bytes();
            if !found.done() {
                let t = rt::ticks();
                let more = found.on(
                    &mut [
                        card.as_mut().map(|(c, s)| (c, *s)),
                        cf.as_mut().map(|(c, s)| (c, *s)),
                    ],
                    &GAME_FOLDERS,
                    &mut || rt::ticks().wrapping_sub(t) < LOOK_TICKS,
                );
                if !more {
                    let _ = rp_logln!(
                        RunLog,
                        "games: {} programs and ports' folders on the cards ({} left out), the last folders in {} us",
                        found.rows().count(),
                        found.over,
                        rt::ticks().wrapping_sub(t) / 13 * 4
                    );
                }
            }
            return Ok(found.page((from, only as u8, typed), (&GAME_FOLDERS, &GAMES), out));
        }
        if what == b"CARDGAMESNEW" {
            if found.done() {
                tell_apart(found, card, cf);
            }
            return Ok(found.games(word.parse().unwrap_or(0), out));
        }
        if what == b"CARDGAMESON" {
            return Ok(found.on_page(word, out));
        }
        let number = u32::from_str_radix(word, 16).map_err(|_| "not an ask")?;
        let row = found.numbered(number).ok_or("not on a card")?;
        // Made once, ever: kit 22.1's log has 29 programs' icons read out of
        // their files 55 times, 150 ms each on the X51v. The store is on
        // the SD card whichever card the program is on.
        let key = row.key();
        if let Some((c, at)) = card.as_mut()
            && let Some(kept) = super::player::kept_picture(c, *at, rp_today::coverart::ICON, key, out)
        {
            return if kept > 0 { Ok(kept) } else { Err(NO_ICON) };
        }
        let slot = if row.card == 0 { &mut *card } else { cf };
        let (c, start) = slot.as_mut().ok_or("no card")?;
        let mut path = [0u8; PATH];
        let path = path_to(&row, &mut path).ok_or("too long a path")?;
        let mut vol = AnyVolume::mount(&mut *c, *start).map_err(|_| "the card not readable")?;
        let (room, work) = scratch.split_at_mut(rp_today::gameicon::PROGRAM_ROOM);
        // (a card that can't be read says nothing of the icon)
        let mut whole = true;
        let shown = rp_today::cardread::with(|scratch| {
            let mut read = |at: u32, b: &mut [u8]| {
                let mut n = 0;
                let r = vol.read_range(path, u64::from(at), b.len() as u64, scratch, &mut |c| {
                    if let Some(o) = b.get_mut(n..n + c.len()) {
                        o.copy_from_slice(c);
                    }
                    n += c.len();
                });
                whole &= r.is_ok();
                r.is_ok() && n == b.len()
            };
            rp_today::gameicon::program(&mut read, room, work, out, ICON)
        });
        if let Some((c, at)) = card.as_mut()
            && (shown || whole)
        {
            let pic = shown.then_some(&out[..ICON * ICON * 4]);
            super::player::keep_picture(c, *at, rp_today::coverart::ICON, key, pic);
        }
        if shown { Ok(ICON * ICON * 4) } else { Err(NO_ICON) }
    })
}

/// Which programs are games (R1236), by what their files call
/// ([`rp_today::gamesigns`]): another begun only within the question's
/// time, each read once, ever ([`rp_today::programs::KEPT`]).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn tell_apart(
    found: &mut Found<'static>,
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
) {
    use rp_today::gamesigns::{game, header};
    use rp_today::programs::KEPT;
    let t = rt::ticks();
    if !found.known() {
        found.recall(&mut |b| {
            let Some((c, at)) = card.as_mut() else {
                return 0;
            };
            let Ok(mut vol) = AnyVolume::mount(&mut *c, *at) else {
                return 0;
            };
            let mut n = 0;
            let _ = rp_today::cardread::with(|scratch| {
                vol.read_range(KEPT, 0, b.len() as u64, scratch, &mut |c| {
                    if let Some(o) = b.get_mut(n..n + c.len()) {
                        o.copy_from_slice(c);
                        n += c.len();
                    }
                })
            });
            n
        });
    }
    let mut read = 0;
    while let Some((row, beside)) = found.next() {
        if read > 0 && rt::ticks().wrapping_sub(t) >= LOOK_TICKS {
            return;
        }
        read += 1;
        let slot = if row.card == 0 { &mut *card } else { &mut *cf };
        let mut path = [0u8; PATH];
        let mut whole = false;
        let is = slot
            .as_mut()
            .zip(path_to(&row, &mut path))
            .and_then(|((c, at), path)| {
                let mut vol = AnyVolume::mount(&mut *c, *at).ok()?;
                whole = true;
                let head = rp_today::cardread::with(|scratch| {
                    header(&mut |at, b| {
                        let mut n = 0;
                        let r =
                            vol.read_range(path, at.into(), b.len() as u64, scratch, &mut |c| {
                                if let Some(o) = b.get_mut(n..n + c.len()) {
                                    o.copy_from_slice(c);
                                }
                                n += c.len();
                            });
                        whole &= r.is_ok();
                        r.is_ok() && n == b.len()
                    })
                });
                Some(game(row.dir, row.name, head, beside))
            });
        found.judged(is.filter(|_| whole));
    }
    let put = found.to_keep().map(|b| {
        let (c, at) = card.as_mut()?;
        let mut vol = AnyVolume::mount(&mut *c, *at).ok()?;
        rp_today::cardread::with(|scratch| vol.put(KEPT, b, scratch).ok())
    });
    if let Some(put) = put {
        let _ = rp_logln!(
            RunLog,
            "games: the programs told apart, {} read in the last {} us, {}",
            read,
            rt::ticks().wrapping_sub(t) / 13 * 4,
            if put.is_some() { "kept" } else { "NOT kept" }
        );
    }
}

/// Game `n` is about to start: the folder its own is in on the SD card, if
/// that is not `Ports`, written where its port reads it. Kept there, so an
/// icon starts it as well; written again only when it is another.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn tell_where(n: u8, card: &mut Option<(Card, u32)>) {
    let Some(folder) = GAME_FOLDERS.get(usize::from(n)) else {
        return;
    };
    let mut path = [0u8; PATH + 1];
    path[0] = b'/';
    let len = FOUND.with(|f| {
        let row = f.as_ref()?.port(folder, 0)?;
        if row.dir.eq_ignore_ascii_case(b"Ports") {
            return None;
        }
        // (the card's own root: the port wants a folder's name)
        let dir = if row.dir.is_empty() { b"." } else { row.dir };
        path.get_mut(1..=dir.len())?.copy_from_slice(dir);
        Some(dir.len() + 1)
    });
    let (Some(len), Some((c, start))) = (len, card.as_mut()) else {
        return;
    };
    rp_hal_x51v::cardsink::settle_sd();
    let at = rp_today::program::GAME_WHERE;
    let put = AnyVolume::mount(&mut *c, *start).is_ok_and(|mut vol| {
        rp_today::cardread::with(|scratch| {
            let mut had = false;
            let same = vol.read_range(at, 0, len as u64 + 1, scratch, &mut |b| {
                had = b == &path[..len];
            });
            same.is_ok() && had || vol.put(at, &path[..len], scratch).is_ok()
        })
    });
    let _ = rp_logln!(
        RunLog,
        "games: the game is in {}{}",
        core::str::from_utf8(&path[..len]).unwrap_or("?"),
        if put { "" } else { ", NOT written for it" }
    );
}

/// A row's whole path into `path`.
fn path_to<'p>(row: &rp_today::programs::Row<'_>, path: &'p mut [u8; PATH]) -> Option<&'p str> {
    let mut n = 0;
    let slash: &[u8] = if row.dir.is_empty() { b"" } else { b"/" };
    for part in [row.dir, slash, row.name] {
        path.get_mut(n..n + part.len())?.copy_from_slice(part);
        n += part.len();
    }
    core::str::from_utf8(&path[..n]).ok()
}
