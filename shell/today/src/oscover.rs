//! Album covers found by the X51v itself (R1040, the owner, 2026-12-24:
//! "I want all of the album stuff to work even if people dont ever
//! download the companion app"): Music's search for a missing cover
//! (`COVER`, R749), with no relay to answer it, read here from MusicBrainz
//! and the Cover Art Archive over the radio's connection while nobody else
//! has it, and handed to Music as the relay hands it (a JPEG of 250
//! pixels, or why there is none).
//!
//! Rule 0. The relay (and before it every desktop tagger: MusicBrainz
//! Picard, iTunes) asks MusicBrainz's search, then the archive for the
//! best match's front picture, on the PC. Here the same two answers are
//! read on the X51v as they come: MusicBrainz's JSON through the radio
//! directory's streaming reader (`Reader::at(3)`: only each match's id and
//! score are kept, never the answer), the picture into the radio's 32 KB
//! answer room it already has, the archive's own 250-pixel copy (the
//! X51v's decoder reads a baseline file whole and a progressive one's first
//! scan), so nothing new is held in RAM. MusicBrainz's rule of one ask a
//! second is kept as the relay keeps it.

use crate::lent::Lent;
use rp_hal_x51v::devices::RunLog;
use rp_player::radiodir::{ID, Reader, SCORE, cover_picture, cover_search};
use rp_shell::Shell;
use rp_today::stream::Now;

/// Matches tried, best first (as the relay's `limit=5`).
const MATCHES: usize = 5;
/// A match MusicBrainz is this sure of, at least (the relay's 80).
const SURE: u32 = 80;
/// MusicBrainz asked at most once in this (its rule: one a second).
const MB_GAP_MS: u64 = 1_100;
/// An answer awaited before it is given up.
const WAIT_MS: u64 = 20_000;
/// The connection waited for while a station or LegacySync has it.
const BUSY_MS: u64 = 30_000;

struct Find {
    on: bool,
    /// 0: MusicBrainz's search; k: match k's picture.
    stage: u8,
    links: Option<u32>,
    began: bool,
    since: u64,
    reader: Reader,
    ids: [[u8; 36]; MATCHES],
    n_ids: u8,
    /// The picture's bytes in the answer room so far.
    got: usize,
    /// When MusicBrainz was last asked (0: never).
    mb_at: u64,
    url: [u8; 200],
    url_n: u8,
}

const IDLE: Find = Find {
    on: false,
    stage: 0,
    links: None,
    began: false,
    since: 0,
    reader: Reader::new(),
    ids: [[0; 36]; MATCHES],
    n_ids: 0,
    got: 0,
    mb_at: 0,
    url: [0; 200],
    url_n: 0,
};

/// The finder's state, used with interrupts on (its pass reads the
/// Wi-Fi: [`Lent`]).
static F: Lent<Find> = Lent::new();

fn idle() -> Find {
    IDLE
}

/// Whether a search or a picture is being read (the Wi-Fi radio kept
/// awake for it, as for the directory's lists).
#[must_use]
pub fn fetching() -> bool {
    F.with(idle, |f| f.on && f.links.is_some()).unwrap_or(false)
}

/// The finder's pass in the loop: a search held for the OS taken, moved
/// on, and answered once it has a cover or none.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn step(shell: &mut Shell, now: u64) {
    let Some(len) = shell.cover_wanted() else {
        F.with(idle, |f| {
            if core::mem::take(&mut f.on) && f.links.is_some() {
                crate::osradio::fetch_done();
            }
        });
        return;
    };
    let mut answer: Option<Result<usize, &'static [u8]>> = None;
    F.with(idle, |f| {
        if !f.on {
            // (R1046: Wi-Fi, or the dock's relay dialing for it)
            if !(crate::oswifi::is_on() || crate::osradio::is_docked()) {
                // (as the relay's absence: Music's sweep stops and says so)
                answer = Some(Err(rp_app::NO_LINK));
                return;
            }
            let mut words = [0u8; 256];
            let k = shell.program_body(0, &mut words[..len.min(256)]);
            let words = &words[..k];
            let (artist, album) = match words.iter().position(|&c| c == b'\n') {
                Some(i) => (&words[..i], &words[i + 1..]),
                None => (&b""[..], words),
            };
            let n = cover_search(artist, album, &mut f.url);
            if album.trim_ascii().is_empty() || n == 0 {
                answer = Some(Err(b"no album named"));
                return;
            }
            (f.on, f.stage, f.links, f.n_ids, f.url_n, f.since) = (true, 0, None, 0, n as u8, now);
        }
        let Some(links) = f.links else {
            // (MusicBrainz's one a second, counted from its last answer)
            if f.stage == 0 && f.mb_at != 0 && now.saturating_sub(f.mb_at) < MB_GAP_MS {
                return;
            }
            match crate::osradio::fetch(&f.url[..usize::from(f.url_n)]) {
                Some(l) => {
                    (f.links, f.began, f.since, f.got) = (Some(l), false, now, 0);
                    f.reader = Reader::at(3);
                }
                None if now.saturating_sub(f.since) > BUSY_MS => {
                    answer = Some(Err(b"a station has the connection"));
                }
                None => {}
            }
            return;
        };
        let mut buf = [0u8; 2048];
        // what came, as far as a pass reads (32 KB at most)
        let mut ended = false;
        for _ in 0..16 {
            match crate::osradio::fetched(links, &mut buf) {
                Some((0, Now::Connecting)) if !f.began => {
                    if now.saturating_sub(f.since) > WAIT_MS {
                        ended = true;
                    }
                    break;
                }
                Some((0, Now::Playing)) => break,
                Some((n, Now::Playing)) => {
                    f.began = true;
                    if f.stage == 0 {
                        let (ids, n_ids) = (&mut f.ids, &mut f.n_ids);
                        f.reader.feed(&buf[..n], &mut |r| {
                            let id = r.get(ID);
                            let k = usize::from(*n_ids);
                            if k < MATCHES && r.count(SCORE) >= SURE && id.len() == 36 {
                                ids[k].copy_from_slice(id);
                                *n_ids += 1;
                            }
                        });
                        if f.reader.done() {
                            ended = true;
                            break;
                        }
                    } else {
                        let got = f.got;
                        let fits = crate::osradio::with_body(|b| {
                            b.get_mut(got..got + n)
                                .map(|o| o.copy_from_slice(&buf[..n]))
                                .is_some()
                        });
                        if !fits {
                            // (too big a picture: the next match)
                            f.got = 0;
                            ended = true;
                            break;
                        }
                        f.got += n;
                    }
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
        crate::osradio::fetch_done();
        f.links = None;
        f.since = now;
        if f.stage == 0 {
            f.mb_at = now;
        } else {
            let got = f.got;
            let whole = crate::osradio::with_body(|b| {
                b.get(..got)
                    .is_some_and(|p| p.starts_with(&[0xFF, 0xD8]) && p.ends_with(&[0xFF, 0xD9]))
            });
            if whole {
                answer = Some(Ok(got));
                return;
            }
        }
        // the next match's picture, if any is left
        f.stage += 1;
        if usize::from(f.stage) > usize::from(f.n_ids) {
            answer = Some(Err(b"no cover found"));
            return;
        }
        let id = f.ids[usize::from(f.stage) - 1];
        f.url_n = cover_picture(&id, &mut f.url) as u8;
    });
    let Some(a) = answer else {
        return;
    };
    F.with(idle, |f| f.on = false);
    match a {
        Ok(n) => {
            let _ = rp_logln!(
                RunLog,
                "music: a cover found by the X51v, {n} bytes, at {now} ms (R1040)"
            );
            crate::osradio::with_body(|b| shell.cover_found(Ok(&b[..n])));
        }
        Err(why) => {
            let _ = rp_logln!(
                RunLog,
                "music: no cover found by the X51v at {now} ms: {} (R1040)",
                core::str::from_utf8(why).unwrap_or("?")
            );
            shell.cover_found(Err(why));
        }
    }
}
