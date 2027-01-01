//! The programs on both cards for the Games card (R682), kept by
//! [`rp_today::programs`]: the list of the last start read back at once,
//! then put right a folder at a time while nothing else is to be done; what
//! a card held goes from the list with it.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::system::{GAME_FOLDERS, GAMES};
use rp_hal_api::BlockDevice;
use rp_today::programs::{Found, PATH};
use rp_today::sent::{self, Sent};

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

/// How many games had their icon looked for while nothing else was to be
/// done, since the cards last changed ([`quiet_step`]).
static ICONS: rt::Global<usize> = rt::Global::new(0);

static FOUND: rt::Global<Option<Found<'static>>> = rt::Global::new(None);

/// What File Explorer sent to the desktop (ADR-0045 rule 20), read from the
/// SD card at the first question for it.
static SENT: rt::Global<Sent> = rt::Global::new(Sent::NONE);

/// `f` with them, as the SD card in the slot has them; what it answers with
/// `true` is news, and kept there.
fn with_sent<T>(
    card: &mut Option<(Card, u32)>,
    f: impl FnOnce(&mut Sent) -> (T, bool),
) -> Result<T, &'static str> {
    SENT.with(|s| {
        if !s.known
            && let Some((c, at)) = card.as_mut()
        {
            sent_read(s, c, *at);
        }
        let (said, news) = f(s);
        if news {
            let (c, at) = card.as_mut().ok_or("no SD card")?;
            sent_kept(s, c, *at)?;
        }
        Ok(said)
    })
}

/// They as that card keeps them. (Its bytes are this frame's alone and the
/// volume `AnyVolume::with`'s: the image's stack rule.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn sent_read(s: &mut Sent, card: &mut Card, at: u32) {
    let mut b = [0u8; sent::BYTES];
    let mut n = 0;
    rp_hal_x51v::cardsink::settle_sd();
    let read = AnyVolume::with(card, at, |vol| {
        let _ = rp_today::cardread::with(|scratch| {
            vol.read_range(sent::KEPT, 0, b.len() as u64, scratch, &mut |c| {
                if let Some(o) = b.get_mut(n..n + c.len()) {
                    o.copy_from_slice(c);
                    n += c.len();
                }
            })
        });
    });
    if read.is_ok() {
        s.read(&b[..n]);
    }
}

/// They kept on that card.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn sent_kept(s: &mut Sent, card: &mut Card, at: u32) -> Result<(), &'static str> {
    let mut b = [0u8; sent::BYTES];
    let n = s.write(&mut b).ok_or("no room")?;
    rp_hal_x51v::cardsink::settle_sd();
    let put = AnyVolume::with(card, at, |vol| {
        rp_today::cardread::with(|scratch| vol.put(sent::KEPT, &b[..n], scratch).is_ok())
    });
    let put = put == Ok(true);
    let _ = rp_logln!(
        RunLog,
        "desktop: {} things sent to it{}",
        s.all().len(),
        if put { "" } else { ", NOT kept" }
    );
    if !put {
        // (what the card has is asked again)
        s.known = false;
        return Err("not kept");
    }
    Ok(())
}

/// `r` sent to the desktop.
pub(super) fn send(r: sent::Rec, card: &mut Option<(Card, u32)>) -> Result<(), &'static str> {
    if card.is_none() {
        return Err("no SD card");
    }
    let room = with_sent(card, |s| {
        let room = s.send(r);
        (room, room)
    })?;
    if room { Ok(()) } else { Err("full") }
}

/// The one sent with that number.
pub(super) fn sent(number: u32, card: &mut Option<(Card, u32)>) -> Option<sent::Rec> {
    with_sent(card, |s| (s.numbered(number).copied(), false)).ok()?
}

/// `CARDGAMESNEW "=number"`: the file with that icon is to be opened.
pub(super) fn opened(what: &[u8], words: &[u8]) -> Option<u32> {
    let w = words
        .strip_prefix(b"=")
        .filter(|_| what == b"CARDGAMESNEW")?;
    u32::from_str_radix(core::str::from_utf8(w).ok()?, 16).ok()
}

/// `CARDGAMESNEW "+number"`: the desktop put its icon on; `"-number"`: it
/// was deleted there.
fn told(word: &str, card: &mut Option<(Card, u32)>) -> Option<Result<usize, &'static str>> {
    let on = match word.as_bytes().first()? {
        b'+' => true,
        b'-' => false,
        _ => return None,
    };
    let number = u32::from_str_radix(&word[1..], 16).ok()?;
    let done = with_sent(card, |s| {
        let news = if on {
            s.put_on(number)
        } else {
            s.delete(number)
        };
        ((), news)
    });
    Some(done.map(|()| 0))
}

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
    ICONS.with(|n| *n = 0);
    if card == 0 {
        SENT.with(|s| s.known = false);
    }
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
        b"CARDGAMES" | b"CARDGAMESCENE" | b"CARDGAMESON" | b"CARDGAMEICON" | b"CARDGAMESNEW"
    )
}

/// `CARDGAMES "from card word"`: a few folders more looked in, then the
/// programs from the `from`th on ([`Found::page`]). `CARDGAMESON "=number
/// number"`: those on the page already ([`Found::on_page`]). `CARDGAMEICON "number"`: that
/// program's own icon, 48 px of ARGB words; `"number number"`: theirs, as
/// many as there is time for ([`icons`]). `CARDGAMESNEW "from"`: a few
/// programs more told apart, then the games ([`Found::games`]); `"from all"`:
/// the installed programs with them ([`Found::installed`]).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn asked(
    (what, words): (&[u8], &[u8]),
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
    out: &mut [u8],
    scratch: &mut [u8],
) -> Result<usize, &'static str> {
    if what == b"CARDGAMESCENE" {
        return scene_piece(words, card, out);
    }
    let word = core::str::from_utf8(words).map_err(|_| "not an ask")?;
    if what == b"CARDGAMESNEW"
        && let Some(r) = told(word, card)
    {
        return r;
    }
    // (what is known is told with no card asked: 24 ms the log's settling
    // took of each question once all was known)
    let known = FOUND.with(|f| f.as_ref().is_some_and(Found::done));
    if !known || what == b"CARDGAMEICON" {
        rp_hal_x51v::cardsink::settle_sd();
        if cf.is_none() {
            *cf = take_cf_card();
        }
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
                look(found, card, cf);
            }
            return Ok(found.page((from, only as u8, typed), (&GAME_FOLDERS, &GAMES), out));
        }
        if what == b"CARDGAMESNEW" {
            if found.looked() && found.next().is_some() {
                rp_hal_x51v::cardsink::settle_sd();
                tell_apart(found, card, cf);
            }
            let (from, all) = match word.strip_suffix(" all") {
                Some(from) => (from, true),
                None => (word, false),
            };
            let from = from.parse().unwrap_or(0);
            if !all {
                return Ok(found.games(from, out));
            }
            // (a file on a card that is out isn't told of)
            let here = [card.is_some(), cf.is_some()];
            return with_sent(card, |s| {
                s.here = here;
                (found.installed(from, out, s), false)
            });
        }
        if what == b"CARDGAMESON" {
            return Ok(found.on_page(word, out));
        }
        if word.contains(' ') {
            return Ok(icons(found, word, (card, cf), out, scratch));
        }
        let number = u32::from_str_radix(word, 16).map_err(|_| "not an ask")?;
        let row = found.numbered(number).ok_or("not on a card")?;
        icon(&row, card, cf, out, scratch)
    })
}

/// The icons of the programs `word` numbers, in one answer: how many of them
/// it speaks of, a bit for each that has one, two bytes of nothing, then the
/// icons. One question an icon had each wait for the page's next turn: 1.4 s
/// for fourteen on the X51v, of which 36 ms were reading. It ends at the
/// first past [`ICONS_US`], so a first look into the programs' own files
/// (150 ms each) holds no page still; the page asks for the rest.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn icons(
    found: &Found<'static>,
    word: &str,
    (card, cf): (&mut Option<(Card, u32)>, &mut Option<(Card, u32)>),
    out: &mut [u8],
    scratch: &mut [u8],
) -> usize {
    const ICONS_US: u32 = 20_000;
    let t = rt::ticks();
    let (head, out) = out.split_at_mut(4);
    head.fill(0);
    let (mut n, mut spoken, mut have) = (0, 0u8, 0u8);
    for w in word.split_ascii_whitespace().take(8) {
        let Some(to) = out.get_mut(n..).filter(|o| o.len() >= ICON * ICON * 4) else {
            break;
        };
        let number = u32::from_str_radix(w, 16).ok();
        let row = number.and_then(|k| found.numbered(k));
        if row.is_some_and(|row| icon(&row, card, cf, to, scratch).is_ok()) {
            have |= 1 << spoken;
            n += ICON * ICON * 4;
        }
        spoken += 1;
        if rt::ticks().wrapping_sub(t) / 13 * 4 > ICONS_US {
            break;
        }
    }
    (head[0], head[1]) = (spoken, have);
    4 + n
}

/// Program `row`'s own icon into `out`: as it is kept, or read out of its
/// file and kept. How long.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn icon(
    row: &rp_today::programs::Row<'_>,
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
    out: &mut [u8],
    scratch: &mut [u8],
) -> Result<usize, &'static str> {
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
    let path = path_to(row, &mut path).ok_or("too long a path")?;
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
    if shown {
        Ok(ICON * ICON * 4)
    } else {
        Err(NO_ICON)
    }
}

/// A step of the look through the cards: a card's kept list read back, or
/// some folders more. Whether there is more.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn look(
    found: &mut Found<'static>,
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
) -> bool {
    use rp_today::programs::LISTS;
    let t = rt::ticks();
    let took = |t: u32| rt::ticks().wrapping_sub(t) / 13 * 4;
    if let Some(k) = found.list_wanted() {
        let sign = sign_of(if k == 0 { &mut *card } else { cf });
        found.list_back(k, sign, &mut |b| {
            let Some((c, at)) = card.as_mut().filter(|_| sign != 0) else {
                return 0;
            };
            let Ok(mut vol) = AnyVolume::mount(&mut *c, *at) else {
                return 0;
            };
            let (mut n, long) = (0, b.len() as u64);
            let _ = rp_today::cardread::with(|scratch| {
                vol.read_range(LISTS[k], 0, long, scratch, &mut |c| {
                    if let Some(o) = b.get_mut(n..n + c.len()) {
                        o.copy_from_slice(c);
                        n += c.len();
                    }
                })
            });
            n
        });
        let _ = rp_logln!(
            RunLog,
            "games: card {k}'s kept list asked for in {} us: {} programs known",
            took(t),
            found.rows().count()
        );
        return true;
    }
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
            took(t)
        );
    }
    more
}

/// What tells the card in a slot from another; 0: none, or not readable.
#[optimize(size)]
fn sign_of(slot: &mut Option<(Card, u32)>) -> u64 {
    let mut b = [0u8; 512];
    slot.as_mut()
        .and_then(|(c, start)| c.read_blocks(*start, &mut b).ok())
        .map_or(0, |()| rp_today::programs::sign(&b))
}

/// The loop has nothing at all to do and no hand is on the X51v: one step
/// of what the Games page needs known. Whether another is owed. Until
/// 2026-12-30 the page asked for all of it as it was opened: 592 questions,
/// 16.6 s of a still screen in front of its own pictures, at every start.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn quiet_step(
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
    (out, scratch): (&mut [u8], &mut [u8]),
) -> bool {
    FOUND.with(|found| {
        let Some(found) = found.as_mut() else {
            return false;
        };
        let due = found.list_due();
        if found.looked() && found.next().is_none() && due.is_none() {
            // (each game's icon before its page asks for it: 135 ms of a
            // still screen apiece on the X51v, 19 at one opening)
            let n = ICONS.with(|n| core::mem::replace(n, *n + 1));
            let Some(row) = found.told().nth(n) else {
                ICONS.with(|i| *i = n);
                return false;
            };
            if cf.is_none() {
                *cf = take_cf_card();
            }
            let _ = icon(&row, card, cf, out, scratch);
            return true;
        }
        rp_hal_x51v::cardsink::settle_sd();
        if cf.is_none() {
            *cf = take_cf_card();
        }
        if !found.looked() {
            look(found, card, cf);
            return true;
        }
        let Some(k) = due else {
            tell_apart(found, card, cf);
            return true;
        };
        let sign = sign_of(if k == 0 { &mut *card } else { cf });
        let put = found
            .list(k, sign)
            .zip(card.as_mut())
            .filter(|_| sign != 0)
            .is_some_and(|(b, (c, at))| {
                AnyVolume::mount(&mut *c, *at).is_ok_and(|mut vol| {
                    let at = rp_today::programs::LISTS[k];
                    rp_today::cardread::with(|scratch| vol.put(at, b, scratch).is_ok())
                })
            });
        let _ = rp_logln!(
            RunLog,
            "games: card {k}'s list {}",
            if put { "kept" } else { "NOT kept" }
        );
        true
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

/// The port about to start told to show its frame rate or not, where the
/// Games page's switch changed since it was told last.
#[inline(never)]
pub(super) fn tell_fps(shell: &mut rp_shell::Shell, says: bool, card: &mut Option<(Card, u32)>) {
    let Some(on) = shell.port_fps_news(says) else {
        return;
    };
    let words: &[u8] = match on {
        0 => b"+cl_showfps 0\n",
        rp_app::system::FPS_LEFT => b"+cl_showfps 1 +rp_fps_left 1\n",
        _ => b"+cl_showfps 1 +rp_fps_left 0\n",
    };
    rp_hal_x51v::cardsink::settle_sd();
    let put = card.as_mut().is_some_and(|(c, start)| {
        AnyVolume::mount(&mut *c, *start).is_ok_and(|mut vol| {
            rp_today::cardread::with(|scratch| {
                vol.put(rp_today::program::GAME_FPS, words, scratch).is_ok()
            })
        })
    });
    if put {
        shell.port_fps_told(on);
    }
    let _ = rp_logln!(
        RunLog,
        "game: told where its frame rate goes, {on}{}",
        if put { "" } else { ", NOT written for it" }
    );
}

/// An old program to run: the card it is on (0 the SD card's slot, 1 the CF
/// card's), its path, its title.
pub(super) struct Old {
    pub(super) number: u32,
    pub(super) card: u8,
    path: ([u8; PATH], u16),
    title: ([u8; 32], u8),
    /// It is a program, not a game: no frame counter lies over its keys
    /// (Pocket RAR's OK), and what is said of it says so.
    pub(super) no_game: bool,
}

impl Old {
    /// Program `number` of the cards' list; `None`: its card has gone. The
    /// page shows its games at once, from what it kept, while the cards are
    /// still being looked through: one tapped before it is come to is looked
    /// for here, no further than it.
    #[optimize(size)]
    pub(super) fn of(
        number: u32,
        card: &mut Option<(Card, u32)>,
        cf: &mut Option<(Card, u32)>,
    ) -> Option<Self> {
        if cf.is_none() {
            *cf = take_cf_card();
        }
        FOUND.with(|f| {
            let f = f.as_mut()?;
            let t = rt::ticks();
            // (looked through, not only its kept list read back: a program put on
            // the card since that was kept is in no list yet, run rs10-tank)
            while f.numbered(number).is_none() && !f.looked() {
                rt::check_in();
                let from = rt::ticks();
                f.on(
                    &mut [
                        card.as_mut().map(|(c, s)| (c, *s)),
                        cf.as_mut().map(|(c, s)| (c, *s)),
                    ],
                    &GAME_FOLDERS,
                    &mut || rt::ticks().wrapping_sub(from) < LOOK_TICKS,
                );
            }
            let row = f.numbered(number);
            let _ = rp_logln!(
                RunLog,
                "games: program {number:08x} to start: {} in {} ms",
                if row.is_some() { "found" } else { "on no card" },
                rt::ticks().wrapping_sub(t) / 3250
            );
            let row = row?;
            let mut path = [0u8; PATH];
            let n = path_to(&row, &mut path)?.len() as u16;
            // its file's name without ".exe": "Half-Life has stopped"
            let stem = row.name.rsplitn(2, |&c| c == b'.').last()?;
            let mut title = [0u8; 32];
            let k = stem.len().min(title.len());
            title[..k].copy_from_slice(&stem[..k]);
            let k = core::str::from_utf8(&title[..k]).map_or_else(|e| e.valid_up_to(), str::len);
            Some(Self {
                number,
                card: row.card,
                path: (path, n),
                title: (title, k as u8),
                no_game: f.no_game(number),
            })
        })
    }

    pub(super) fn path(&self) -> &str {
        core::str::from_utf8(&self.path.0[..usize::from(self.path.1)]).unwrap_or("")
    }

    pub(super) fn title(&self) -> &str {
        core::str::from_utf8(&self.title.0[..usize::from(self.title.1)]).unwrap_or("The game")
    }
}

/// The number of the program called `name` on `card` whose bytes start at
/// cluster `first`: the file tapped itself, whatever else has its name.
/// The cards are looked through no further than it.
#[inline(never)]
#[optimize(size)]
pub(super) fn number_of(
    (card, name, first): (u8, &[u8], u32),
    sd: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
) -> Option<u32> {
    FOUND.with(|f| {
        let f = f.as_mut()?;
        let (mut n, mut path) = (0, [0u8; PATH]);
        loop {
            rt::check_in();
            let told = f.called(card, name).nth(n);
            if let Some(row) = told {
                n += 1;
                let (c, start) = if card == 0 { &mut *sd } else { &mut *cf }.as_mut()?;
                let mut vol = AnyVolume::mount(&mut *c, *start).ok()?;
                let at = path_to(&row, &mut path).and_then(|p| vol.found(p).ok());
                if at.is_some_and(|a| a.first == first) {
                    return Some(row.number());
                }
                continue;
            }
            if f.looked() {
                return None;
            }
            let from = rt::ticks();
            f.on(
                &mut [
                    sd.as_mut().map(|(c, s)| (c, *s)),
                    cf.as_mut().map(|(c, s)| (c, *s)),
                ],
                &GAME_FOLDERS,
                &mut || rt::ticks().wrapping_sub(from) < LOOK_TICKS,
            );
        }
    })
}

/// Where program `number`'s last scene is kept, always on the SD card.
fn scene_path(number: u32, out: &mut [u8; 29]) -> &str {
    out.copy_from_slice(b"RetroPane/scenes/00000000.565");
    for (k, o) in out[17..25].iter_mut().enumerate() {
        *o = b"0123456789abcdef"[(number >> (28 - 4 * k) & 15) as usize];
    }
    core::str::from_utf8(out).unwrap_or("")
}

/// `CARDGAMESCENE "number from len"`: a piece of a program's last scene,
/// and a byte more, as of a port's last frame ("where you left off").
#[inline(never)]
#[optimize(size)]
pub(super) fn scene_piece(
    words: &[u8],
    card: &mut Option<(Card, u32)>,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let words = core::str::from_utf8(words).map_err(|_| "not an ask")?;
    let mut w = words.split(' ');
    let number = w.next().and_then(|w| u32::from_str_radix(w, 16).ok());
    let mut size = || w.next().and_then(|w| w.parse::<usize>().ok());
    let (Some(number), Some(from), Some(len)) = (number, size(), size()) else {
        return Err("not an ask");
    };
    let (c, start) = card.as_mut().ok_or("no card")?;
    rp_hal_x51v::cardsink::settle_sd();
    let mut path = [0; 29];
    let path = scene_path(number, &mut path);
    rp_today::cardfiles::piece_of(&mut *c, *start, &[path], from as u64, len, out)?;
    *out.get_mut(len).ok_or("no room")? = 1;
    Ok(len + 1)
}

/// The scene a program left on the glass, taken off it: read from the
/// 2700G's memory by the plane the chip still shows, before the shell's own
/// screen goes back, so whatever way it ended there is one and the program is
/// asked nothing. Only the copy is made here, into the room no game needs now
/// ([`keep_scene`] makes the picture of it once the shell's screen is up:
/// both together held the game's last picture still for 0.7 to 0.9 s). A
/// screen of one color says nothing of a game, and one still as the shell
/// left it (`before`, the shell's own copy) is no game's at all (nor one half
/// of it still so): what was kept before stays. Whether there is one.
#[inline(never)]
#[optimize(size)]
pub(super) fn take_scene<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    regs: &mut R,
    mem: &M,
    before: Option<&[u32]>,
    old: bool,
) -> bool {
    use rp_drv_mbx_display::{PixelFormat, Plane, reg};
    let t0 = rt::ticks();
    let plane = Plane::decode(
        regs.read32(reg::GSCTRL),
        regs.read32(reg::GSCADR),
        regs.read32(reg::GSADR),
        rp_hal_x51v::MBX_VRAM_SIZE as usize,
    )
    .filter(|p| p.format == PixelFormat::Rgb565 && p.width >= 480 && p.height >= 640);
    let Some(plane) = plane else {
        let _ = rp_logln!(
            RunLog,
            "games: no last scene: the chip shows no whole picture"
        );
        return false;
    };
    let took = rp_kernel_os::with_game_file(|room| {
        let shot = rp_hal_mem::bytes_as_words_mut(room.get_mut(SHOT_AT..SHOT_AT + SHOT)?)?;
        let copy = |shot: &mut [u32], offset: usize, stride: usize| {
            for (y, row) in shot.chunks_exact_mut(240).enumerate() {
                let at = offset + y * stride;
                for (x, w) in row.iter_mut().enumerate() {
                    *w = mem.load(at + 4 * x).unwrap_or(0);
                }
            }
        };
        copy(shot, plane.offset, plane.stride);
        // (looked at in some 600 places all over it)
        let look = |k: usize| (8 + k) * 240 + (8 + k * 7 % 460) / 2;
        let flat = (0..600).all(|k| shot[look(k)] == shot[look(0)]);
        let same = |k: &usize| before.is_some_and(|w| w.get(look(*k)) == Some(&shot[look(*k)]));
        // (half of it: a program that got no further than a box over the
        // shell's screen has no scene of its own)
        let ours = (0..600).filter(same).count() >= 300;
        // (one from before its quit menu, if the program had one put aside:
        // looked at first, for it may be of one color, a room gone dark)
        let says =
            core::array::from_fn(|k| mem.load(rp_last_scene::ASIDE_SAYS + 4 * k).unwrap_or(0));
        let aside = rp_last_scene::aside(says, t0, 3250).filter(|_| old && !ours);
        let Some(k) = aside else {
            return Some((flat, ours));
        };
        let from = rp_last_scene::ASIDE[k];
        let some = |k: usize| mem.load(from + (8 + k) * 960 + 4 * ((8 + k * 7 % 460) / 2));
        if (0..600).all(|k| some(k) == some(0)) {
            return Some((flat, ours));
        }
        copy(shot, from, 960);
        let _ = rp_logln!(RunLog, "games: the scene is one put aside while it ran");
        Some((false, false))
    })
    .flatten();
    let _ = rp_logln!(
        RunLog,
        "games: the last scene {} in {} ms",
        match took {
            Some((_, true)) => "is none: it drew nothing",
            Some((true, _)) => "one color, not kept",
            Some(_) => "copied",
            None => "has no room",
        },
        rt::ticks().wrapping_sub(t0) / 3250
    );
    if rt::LAPS {
        // (as in `rt::lap`'s marks along the kernel's `program_turn`)
        const PARTS: [&str; 10] = [
            "out, the program, in",
            "whose wait",
            "the time",
            "a wait, and who is next",
            "a wake, and who is next",
            "the alarm",
            "the way to the switch",
            "the switch",
            "after it",
            "the answer",
        ];
        for (name, [sum, n]) in PARTS.iter().zip(rt::laps()) {
            let _ = rp_logln!(
                RunLog,
                "BENCH switch_part {name}: {} cycles, {n} times",
                sum / n.max(1)
            );
        }
        for (set, [a, b, c, cycles]) in rt::LAP_EVENTS.iter().zip(rt::lap_counts()) {
            for (what, n) in set.iter().zip([a, b, c]) {
                let _ = rp_logln!(
                    RunLog,
                    "BENCH switch_count {what:?}: {} a switch, of {} cycles",
                    n / rt::LAP_SPAN,
                    cycles / rt::LAP_SPAN
                );
            }
        }
    }
    let good = took == Some((false, false));
    if !good {
        no_scene();
    }
    good
}

/// The glass's bytes, and where they lie in the room, past the picture made.
const SHOT: usize = 480 * 640 * 2;
const SHOT_AT: usize = rp_last_scene::BYTES.next_multiple_of(4096);

/// (the kernel's room is zeros between games)
fn no_scene() {
    let _ = rp_kernel_os::with_game_file(|room| {
        if let Some(room) = room.get_mut(..SHOT_AT + SHOT) {
            room.fill(0);
        }
    });
}

/// What [`take_scene`] took, kept as program `number`'s picture; `held`: which
/// way the program was.
#[inline(never)]
#[optimize(size)]
pub(super) fn keep_scene(number: u32, held: u8, card: &mut Option<(Card, u32)>) {
    let t0 = rt::ticks();
    let mut number_path = [0; 29];
    let path = scene_path(number, &mut number_path);
    let put = rp_kernel_os::with_game_file(|room| {
        let (room, shot) = room.split_at_mut_checked(SHOT_AT)?;
        let (shot, rest) = shot.split_at_mut_checked(SHOT)?;
        let shot = rp_hal_mem::bytes_as_words(shot)?;
        // (a row's sums, past them both: 5 KB is too much for the stack)
        let rest = rp_hal_mem::bytes_as_words_mut(rest)?;
        let (lines, sum) = rest.split_first_chunk_mut()?;
        let sum = sum.as_chunks_mut().0.first_chunk_mut()?;
        let glass = |x: usize, y: usize| {
            shot.get(y * 240 + x / 2)
                .map_or(0, |w| (w >> (16 * (x & 1))) as u16)
        };
        // (past four: only what the program seemed to be; the picture is
        // looked at, and says so if it can)
        let held = match held.checked_sub(4) {
            Some(guess @ 1..) => match rp_last_scene::lies(glass, lines) {
                Some(true) => 4,
                Some(false) => 1,
                None => guess,
            },
            _ => held,
        };
        // (upright as the program was held: `Costs::held`)
        let upright = matches!(held, 1 | 3);
        let screen = if upright {
            (480, 640)
        } else {
            rp_last_scene::SCREEN
        };
        // (turned a quarter, its left edge at the glass's foot, as nearly
        // every landscape program draws on this glass)
        let at = |x: usize, y: usize| match held {
            1 => glass(x, y),
            2 => glass(479 - y, x),
            3 => glass(479 - x, 639 - y),
            _ => glass(y, 639 - x),
        };
        let made = rp_last_scene::pictures_of(screen, at, |v| v, room, sum);
        let (c, at) = card.as_mut().filter(|_| made)?;
        rp_hal_x51v::cardsink::settle_sd();
        AnyVolume::with(&mut *c, *at, |vol| {
            rp_today::cardread::with(|scratch| {
                vol.put(path, &room[..rp_last_scene::BYTES], scratch)
            })
        })
        .ok()?
        .ok()
    })
    .flatten();
    no_scene();
    let _ = rp_logln!(
        RunLog,
        "games: the last scene {} as {path} in {} ms",
        if put.is_some() { "kept" } else { "NOT kept" },
        rt::ticks().wrapping_sub(t0) / 3250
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
