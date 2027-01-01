//! A radio song's album cover found by the X51v itself (R1051, 2026-12-24,
//! and fast): Music asks `ask cover song:<artist>\t<song>` as it asks a
//! station's sleeve, from the station's own title; the cover is read here
//! over the side connection (`osradio::side_fetch`), beside the playing
//! station, and handed to Music in the sleeve's pieces (`take`).
//!
//! Rule 0. The relay and every desktop tagger ask MusicBrainz, then the
//! Cover Art Archive: one request a second (MusicBrainz's rule) and the
//! picture's last hop on archive.org over https only, so a second TLS
//! session beside an https station. Measured from the PC (2026-12-24):
//! Deezer's search answers plain http in about 0.2 s and is built to match
//! a song by its words, and its 250-pixel covers are baseline JPEGs (what
//! the X51v's decoder reads whole) from its CDN over plain http, 8 KB in
//! 56 ms. So: no TLS, no wait between asks, two short answers, and the
//! station's TLS never shared. The answer's room is the side's own
//! ([`crate::osradio::with_side_body`]), in the RAM pool.

use crate::lent::Lent;
use rp_hal_x51v::devices::RunLog;
use rp_player::radiodir::{song_cover_url, song_search};
use rp_today::stream::Now;

/// An answer awaited before it is given up.
const WAIT_MS: u64 = 15_000;
/// The side connection waited for while another read has it.
const BUSY_MS: u64 = 10_000;
/// The search's answer kept to read (one match: about 2 KB).
const SEARCH_MAX: usize = 6 * 1024;

/// The search answered, with none.
const NO_COVER: &[u8] = b"no cover for that song";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// The search asked for; then the picture.
    Search,
    Picture,
    /// The picture in, its length.
    Ready(usize),
    Failed(&'static [u8]),
}

struct Song {
    stage: Stage,
    links: Option<u32>,
    began: bool,
    since: u64,
    got: usize,
    url: [u8; 240],
    url_n: usize,
    /// The search last asked for (`url` turns into the picture's): the
    /// same song asked again is the one in or on its way.
    asked: [u8; 240],
    asked_n: usize,
}

const IDLE: Song = Song {
    stage: Stage::Idle,
    links: None,
    began: false,
    since: 0,
    got: 0,
    url: [0; 240],
    url_n: 0,
    asked: [0; 240],
    asked_n: 0,
};

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Song>();
static F: Lent<Song> = Lent::new();

/// R1067: the last searches the finder has no cover for, each by its hash
/// (0: none), the oldest given up first: today-0270 has the same song
/// looked for again by each program that shows it and at each return. Only
/// "no cover for that song" is remembered, never a connection's failure.
static MISSED: rp_hal_pxa27x::rt::Global<([u32; 32], u8)> =
    rp_hal_pxa27x::rt::Global::new(([0; 32], 0));

pub fn named(search: &[u8]) -> u32 {
    let h = search.iter().fold(0x811C_9DC5u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    h.max(1)
}

fn idle() -> Song {
    IDLE
}

/// Whether a song's cover is being read (the Wi-Fi kept awake for it).
#[must_use]
pub fn fetching() -> bool {
    F.with(idle, |f| matches!(f.stage, Stage::Search | Stage::Picture))
        .unwrap_or(false)
}

/// Music's ask (`<artist>\t<song>`): the search begun in place of any
/// before. `false`: no words, or no connection to read them over.
pub fn ask(words: &[u8], now: u64) -> bool {
    if !(crate::oswifi::is_on() || crate::osradio::is_docked()) {
        return false;
    }
    let mut search = [0u8; 240];
    let n = song_search(words, &mut search);
    if n == 0 {
        return false;
    }
    F.with(idle, |f| {
        // R1060 (today-0269: each song's cover fetched twice, Today's card
        // and the Music app asking apart): the same song's cover, in or on
        // its way, is kept, never fetched again
        if f.asked[..f.asked_n] == search[..n]
            && matches!(f.stage, Stage::Search | Stage::Picture | Stage::Ready(_))
        {
            return true;
        }
        if f.links.is_some() {
            crate::osradio::side_done();
        }
        // (the side connection and its room are the song's now: R1050)
        crate::oslogo::forget();
        *f = IDLE;
        f.url[..n].copy_from_slice(&search[..n]);
        f.asked[..n].copy_from_slice(&search[..n]);
        (f.url_n, f.asked_n) = (n, n);
        let h = named(&search[..n]);
        if MISSED.with(|m| m.0.contains(&h)) {
            // (its line is in the log already)
            (f.stage, f.since) = (Stage::Failed(NO_COVER), u64::MAX);
            return true;
        }
        (f.stage, f.since) = (Stage::Search, now);
        true
    })
    .unwrap_or(false)
}

/// The cover asked for, once it is in: its length (four bytes) and its
/// bytes from `from` as far as `out` has room; `Err`: why there is none;
/// `None`: not in yet.
pub fn take(from: usize, out: &mut [u8]) -> Option<Result<usize, usize>> {
    let stage = F.with(idle, |f| f.stage)?;
    match stage {
        Stage::Ready(n) => piece(n, from, out),
        Stage::Failed(why) => {
            let k = why.len().min(out.len());
            out[..k].copy_from_slice(&why[..k]);
            Some(Err(k))
        }
        Stage::Idle => {
            let why = b"no cover asked for";
            let k = why.len().min(out.len());
            out[..k].copy_from_slice(&why[..k]);
            Some(Err(k))
        }
        Stage::Search | Stage::Picture => None,
    }
}

/// The `n`-byte picture in the side's room, from `from`, as [`take`] hands
/// it over.
pub fn piece(n: usize, from: usize, out: &mut [u8]) -> Option<Result<usize, usize>> {
    let from = from.min(n);
    let k = (n - from).min(out.len().saturating_sub(4));
    out.get_mut(..4)?.copy_from_slice(&(n as u32).to_le_bytes());
    crate::osradio::with_side_body(|b| out[4..4 + k].copy_from_slice(&b[from..from + k]));
    Some(Ok(4 + k))
}

/// Whether a song's cover is on its way, or just in and not yet taken: a
/// logo no one plays for waits (R1050).
pub fn busy(now: u64) -> bool {
    F.with(idle, |f| match f.stage {
        Stage::Search | Stage::Picture => true,
        Stage::Ready(_) => now.saturating_sub(f.since) < 5_000,
        Stage::Idle | Stage::Failed(_) => false,
    })
    .unwrap_or(false)
}

/// The side's room is a logo's now (R1050): the cover in it, or on its way,
/// is let go.
pub fn forget() {
    let _ = F.with(idle, |f| {
        if f.links.is_some() {
            crate::osradio::side_done();
        }
        *f = IDLE;
    });
}

/// The finder's pass in the loop: the search, then the picture, read over
/// the side connection as they come.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn step(now: u64) {
    let mut said: Option<(bool, usize)> = None;
    F.with(idle, |f| {
        if !matches!(f.stage, Stage::Search | Stage::Picture) {
            return;
        }
        let Some(links) = f.links else {
            match crate::osradio::side_fetch(&f.url[..f.url_n]) {
                Some(l) => (f.links, f.began, f.since, f.got) = (Some(l), false, now, 0),
                None if now.saturating_sub(f.since) > BUSY_MS => {
                    f.stage = Stage::Failed(b"the side connection stayed busy");
                }
                None => {}
            }
            return;
        };
        let max = if f.stage == Stage::Search {
            SEARCH_MAX
        } else {
            usize::MAX
        };
        let mut ended = false;
        let mut lost = false;
        for _ in 0..16 {
            let got = f.got;
            let r = crate::osradio::with_side_body(|b| {
                let room = b.len().min(max);
                let to = b.get_mut(got..room)?;
                if to.is_empty() {
                    return Some((usize::MAX, Now::Playing));
                }
                crate::osradio::side_fetched(links, to)
            });
            match r {
                Some((usize::MAX, _)) => {
                    // (past the room: a search's tail never needed, a
                    // picture too big to be a 250-pixel cover)
                    lost = f.stage == Stage::Picture;
                    ended = true;
                    break;
                }
                Some((0, Now::Connecting)) if !f.began => {
                    if now.saturating_sub(f.since) > WAIT_MS {
                        lost = true;
                        ended = true;
                    }
                    break;
                }
                Some((0, Now::Playing)) => {
                    if now.saturating_sub(f.since) > WAIT_MS {
                        lost = true;
                        ended = true;
                    }
                    break;
                }
                Some((n, Now::Playing)) => {
                    f.began = true;
                    f.got += n;
                }
                // the answer ended (its connection closed), refused or let go
                _ => {
                    ended = true;
                    break;
                }
            }
        }
        if !ended {
            return;
        }
        crate::osradio::side_done();
        f.links = None;
        let got = f.got;
        if lost || got == 0 {
            f.stage = Stage::Failed(if f.stage == Stage::Search {
                b"the search didn't answer"
            } else {
                b"the picture didn't come"
            });
            return;
        }
        if f.stage == Stage::Search {
            let mut url = [0u8; 240];
            let n = crate::osradio::with_side_body(|b| song_cover_url(&b[..got], &mut url));
            if n == 0 {
                f.stage = Stage::Failed(NO_COVER);
                let h = named(&f.asked[..f.asked_n]);
                MISSED.with(|m| {
                    m.0[usize::from(m.1) % 32] = h;
                    m.1 = (m.1 + 1) % 32;
                });
                return;
            }
            (f.url, f.url_n, f.stage, f.since) = (url, n, Stage::Picture, now);
            said = Some((false, got));
            return;
        }
        let whole = crate::osradio::with_side_body(|b| {
            b[..got].starts_with(&[0xFF, 0xD8]) && b[..got].ends_with(&[0xFF, 0xD9])
        });
        f.stage = if whole {
            said = Some((true, got));
            Stage::Ready(got)
        } else {
            Stage::Failed(b"the picture wasn't whole")
        };
    });
    match said {
        Some((false, n)) => {
            let _ = rp_logln!(
                RunLog,
                "radio: a song's cover searched, {n} bytes, at {now} ms (R1051)"
            );
        }
        Some((true, n)) => {
            let _ = rp_logln!(
                RunLog,
                "radio: a song's cover in, {n} bytes, at {now} ms (R1051)"
            );
        }
        None => {}
    }
    let failed = F.with(idle, |f| match f.stage {
        Stage::Failed(w) if f.since != u64::MAX => {
            f.since = u64::MAX;
            Some(w)
        }
        _ => None,
    });
    if let Some(Some(w)) = failed {
        let _ = rp_logln!(
            RunLog,
            "radio: no song cover at {now} ms: {} (R1051)",
            core::str::from_utf8(w).unwrap_or("?")
        );
    }
}
