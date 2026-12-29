//! The X51v's screen live on LegacySync's X51v page (R827;
//! `rp_hublink::screen` is what goes over the link): the screen recorder's
//! own stream, sent over the side connection instead of to the card.
//!
//! While that page is open and looks, and only then. Closed, the stream is
//! only held: opened again it goes on at the byte the PC has, so a picture
//! is sent once a start of the X51v. It gives way to a cover asked for, to
//! a recording, and to a game; what plays keeps its share of the air.

use rp_player::plain::Due;
use rp_player::screen::{NAME, Place};
use rp_today::rec::{FULL_ENOUGH, RING};
use rp_today::stream::Now;

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::osradio;

/// The connection awaited so long.
const OPEN_MS: u64 = 20_000;
/// The most sent in a pass: the side connection's room.
const PASS: usize = 4096;
/// Beside a stream or a headset's music: a piece this often, 20 KB/s.
const BESIDE_MS: u64 = 25;
/// A pack's file read this much a pass, while nothing moves (32 KB is 30
/// ms of the card).
const READ: usize = 8 * 1024;
/// The start's wallpaper goes on while the ring holds less than this.
const ROOMY: u64 = RING as u64 / 4;

/// How far the wallpaper has gone into a new stream.
#[derive(Clone, Copy)]
struct Wall {
    part: u8,
    off: u64,
    at: u32,
}

#[derive(Clone, Copy)]
struct State {
    /// The PC's page looks.
    want: bool,
    due: Due,
    /// The side connection's count as it was opened, and when.
    links: Option<(u32, u64)>,
    /// What the PC holds, as it says it; what is answered.
    there: ([u8; Place::BYTES], usize),
    answered: bool,
    /// The stream, 0 before the first; what of its wallpaper has gone; the
    /// wallpaper it is of.
    id: u32,
    wall: Option<Wall>,
    wall_id: u32,
    /// A game had the 2700G since.
    lent: bool,
    /// The page bands made while nobody looked (counted), and as many as
    /// the stream lacks none of.
    bands: (u32, u32),
    /// When a piece went beside a stream; when the screen was last drawn
    /// whole for this.
    sent: u64,
    drawn: u64,
    /// Bytes sent, when it began.
    count: (u64, u64),
}

static L: rt::Global<State> = rt::Global::new(State {
    want: false,
    due: Due::new(),
    links: None,
    there: ([0; Place::BYTES], 0),
    answered: false,
    id: 0,
    wall: None,
    wall_id: 0,
    lent: false,
    bands: (0, 0),
    sent: 0,
    drawn: 0,
    count: (0, 0),
});

/// The recorder goes to the card, or the machine to a game: the stream is
/// over (`for_good`), or held.
#[inline(never)]
#[optimize(size)]
pub(super) fn let_go(r: &mut Recording, now: u64, for_good: bool) {
    let was = L.with(|l| {
        if for_good {
            l.id = 0;
        } else {
            l.lent = true;
        }
        l.links.take().is_some()
    });
    if was {
        osradio::side_done();
    }
    if r.to_link() {
        said(r, now, if for_good { "over" } else { "held for a game" });
        r.live = None;
    }
}

/// The connection taken by someone who won't wait (a cover): the stream
/// goes on after.
pub(crate) fn give_way() {
    if L.with(|l| l.links.take().is_some()) {
        osradio::side_done();
    }
}

/// Whether the screen is on its way to the PC: Wi-Fi is kept awake for it.
pub(crate) fn busy() -> bool {
    L.with(|l| l.links.is_some())
}

/// A page's band made with nobody looking: the stream lacks it.
pub(super) fn band_missed() {
    L.with(|l| l.bands.0 = l.bands.0.wrapping_add(1));
}

#[inline(never)]
#[optimize(size)]
fn said(r: &Recording, now: u64, how: &str) {
    let Some(l) = r.live.as_ref() else { return };
    let (sent, from) = L.with(|l| l.count);
    let _ = rp_logln!(
        RunLog,
        "live screen: {how} at {now} ms after {} ms: {} bytes sent; {} frames, {} same, {} before their pictures, {} waited; the CPU {} us a frame, {} us at most at once (R827)",
        now.saturating_sub(from),
        r.ring.sent().saturating_sub(sent),
        r.rec.frames,
        r.rec.same,
        r.rec.early,
        r.rec.waited,
        l.rec_us / r.rec.frames.max(1),
        l.rec_worst
    );
}

/// Every page made again, into what records from now on (their pictures
/// were made before it began), none half made kept.
#[inline(never)]
#[optimize(size)]
pub(super) fn pages_afresh(pages: &mut [Page; 3], ls: &mut Loop<'static>) {
    for (_, k) in pages.iter_mut().flatten() {
        *k ^= 1;
    }
    // R905 (2026-12-19: the video left out the top half of Weather's
    // Hourly page): a page being made ahead a band at a time had its bands
    // above the one in hand made before the recording, never in it; it
    // starts over from its top
    if let Some((job, i, _, _)) = ls.page_job.as_mut() {
        let _ = rp_logln!(
            RunLog,
            "recorder: page {i} was made ahead to row {}: started over from its top, into the recording (R905)",
            job.top
        );
        job.top = 0;
        job.key = rp_today::KEY_START;
    }
    ls.pages_check = true;
}

/// A pass: the connection kept or let go, the stream begun, sent on.
#[inline(never)]
#[optimize(size)]
pub(super) fn live_pass(
    ls: &mut Loop<'static>,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    pages: &mut [Page; 3],
    still: bool,
    now: u64,
) {
    let link = osradio::link_there();
    let mut l = L.with(|l| *l);
    if let Some(w) = osradio::screen_wanted() {
        l.want = w;
    }
    l.want &= link != 0;
    let t0 = rt::ticks();
    step(&mut l, ls, card, shell, pages, still, now);
    L.with(|x| *x = l);
    slow_piece("the live screen", t0);
}

#[inline(never)]
#[optimize(size)]
fn step(
    l: &mut State,
    ls: &mut Loop<'static>,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    pages: &mut [Page; 3],
    still: bool,
    now: u64,
) {
    let r = &mut *ls.recording;
    let mine = r.to_link();
    if !l.want || r.asked.is_some() || (r.live.is_some() && !mine) {
        if l.links.take().is_some() {
            osradio::side_done();
        }
        if mine {
            said(r, now, "held");
            r.live = None;
        }
        l.due = Due::new();
        return;
    }
    // the stream made on while its connection is away: held, not lost
    if mine {
        kept_whole(l, ls, shell, pages, still, now);
        if ls.recording.live.is_none() {
            return;
        }
    }
    let Some((links, since)) = l.links else {
        open(l, now);
        return;
    };
    let (state, at) = osradio::side_at();
    if at > links.wrapping_add(1) {
        // (another has it)
        l.links = None;
        return;
    }
    if state != Now::Playing {
        if l.there.1 > 0 || now.saturating_sub(since) > OPEN_MS || state == Now::Idle {
            osradio::side_done();
            l.links = None;
            l.due.lost(now, l.answered);
        }
        return;
    }
    if !l.answered {
        greet(l, ls, now);
        return;
    }
    // (the PC says it is there: nothing of it is wanted)
    let mut b = [0u8; 16];
    while osradio::side_read(&mut b) == b.len() {}
    if l.wall.is_some() {
        wall(l, ls, card, shell, pages, still, now);
    }
    let r = &mut *ls.recording;
    let beside = osradio::playing() || hs_music();
    if beside && now.saturating_sub(l.sent) < BESIDE_MS {
        return;
    }
    l.sent = now;
    let most = if beside { 512 } else { PASS };
    r.ring.give(&mut osradio::side_tell, most);
}

/// The side connection taken for the stream.
#[optimize(size)]
fn open(l: &mut State, now: u64) {
    if !l.due.now(now) || osradio::side_busy() {
        return;
    }
    match osradio::raw_open(NAME) {
        Some(n) => {
            l.links = Some((n, now));
            (l.there.1, l.answered) = (0, false);
        }
        None => l.due.lost(now, false),
    }
}

/// What the PC holds read, and answered with where the stream goes on: from
/// there, or a new one.
#[inline(never)]
#[optimize(size)]
fn greet(l: &mut State, ls: &mut Loop<'static>, now: u64) {
    let n = l.there.1;
    l.there.1 += osradio::side_read(&mut l.there.0[n..]);
    if l.there.1 < Place::BYTES {
        return;
    }
    let r = &mut *ls.recording;
    let there = Place::read(&l.there.0);
    let on = l.id != 0
        && there.id == l.id
        && l.wall_id == ls.wall_id
        && r.rec.stopped().is_none()
        && r.ring.back_to(there.at);
    let to = if on {
        there
    } else {
        Place {
            id: (rt::ticks() | 1).max(l.id.wrapping_add(2)),
            at: 0,
        }
    };
    if !osradio::side_tell(&to.bytes()) {
        // (12 bytes on a connection just opened: it is no use)
        osradio::side_done();
        l.links = None;
        l.due.lost(now, false);
        return;
    }
    l.answered = true;
    l.due = Due::new();
    if !on {
        r.live = None;
        l.id = to.id;
        l.wall_id = ls.wall_id;
        l.wall = Some(Wall {
            part: 0,
            off: 0,
            at: 0,
        });
        l.lent = false;
        r.ring.stream();
        let mut sink = rp_today::rec::ToCard {
            ring: &mut r.ring,
            write: &mut |_, _| false,
        };
        r.rec.restart(REC_BUILD, now, &mut sink);
        r.rec.at_once();
    }
    if r.live.is_none() {
        l.count = (to.at, now);
        let _ = rp_logln!(
            RunLog,
            "live screen: {} at {now} ms over {}, from byte {} (R827)",
            if on { "on" } else { "begun" },
            if osradio::side_docked() {
                "the dock"
            } else {
                "wi-fi"
            },
            to.at
        );
        if l.wall.is_none() {
            begin(l, r, now);
        }
    }
}

/// The screen's frames go into the stream from here on, all it shows drawn
/// once more.
#[optimize(size)]
fn begin(l: &mut State, r: &mut Recording, now: u64) {
    if core::mem::take(&mut l.lent) {
        r.rec.lent_back();
    }
    r.live = Some(RecLive::new(None, [0; 64], now));
}

/// The wallpaper's next piece into a new stream; after its last the screen
/// follows.
#[inline(never)]
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
fn wall(
    l: &mut State,
    ls: &mut Loop<'static>,
    card: &mut Option<(Card, u32)>,
    shell: &Shell,
    pages: &mut [Page; 3],
    still: bool,
    now: u64,
) {
    use rp_app::system::Wallpaper;
    use rp_capture::event::{WALL_LAST, WALL_PACKED, WALL_PART, WALL_SQUEEZED};
    let Some(mut w) = l.wall else { return };
    let r = &mut *ls.recording;
    if r.ring.pending() > ROOMY {
        return;
    }
    let at = w.at as usize;
    let mut how = WALL_PACKED;
    let mut own: &[u8] = &[];
    let piece: &[u8] = match shell.system().wallpaper {
        // (dimmed for the night, or the picture: as the screen has it)
        _ if ls.sys.dimmed => {
            how = WALL_SQUEEZED;
            &*ls.wallpaper
        }
        Wallpaper::Own => {
            how = WALL_SQUEEZED;
            &*ls.wallpaper
        }
        Wallpaper::BuiltIn => WALLPAPER_PACKED,
        Wallpaper::Pack(n) => {
            if !still {
                return;
            }
            let stem = [b'W', b'P', b'F', b'0', b'0' + n.min(9)];
            let room = &mut ls.map_scratch[..READ];
            let got = card
                .as_mut()
                .and_then(|(c, start)| read_chunk(c, *start, stem, w.part, w.off, room));
            match got {
                Some(0) => {
                    (w.part, w.off) = (w.part + 1, 0);
                    l.wall = Some(w);
                    return;
                }
                Some(n) => {
                    w.off += n as u64;
                    own = &ls.map_scratch[..n];
                }
                // (its end, or the card out: what it has shows the glass)
                None => how |= WALL_LAST,
            }
            own
        }
    };
    let pack = matches!(shell.system().wallpaper, Wallpaper::Pack(_)) && how & WALL_SQUEEZED == 0;
    let piece = if pack {
        piece
    } else {
        let end = (at + rp_capture::PIC_PART).min(piece.len());
        if end == piece.len() {
            how |= WALL_LAST;
        }
        &piece[at..end]
    };
    let mut head = [how, 0, 0, 0, 0, 0, 0];
    head[1..5].copy_from_slice(&w.at.to_le_bytes());
    head[5..].copy_from_slice(&(piece.len() as u16).to_le_bytes());
    let mut sink = rp_today::rec::ToCard {
        ring: &mut r.ring,
        write: &mut |_, _| false,
    };
    if how & WALL_SQUEEZED != 0 {
        r.rec
            .event_squeezed(now, WALL_PART, &head, piece, &mut sink);
    } else {
        r.rec.event_with(now, WALL_PART, &head, piece, &mut sink);
    }
    w.at += piece.len() as u32;
    l.wall = (how & WALL_LAST == 0).then_some(w);
    if l.wall.is_none() {
        begin(l, r, now);
        l.bands.1 = l.bands.0;
        pages_afresh(pages, ls);
    }
}

/// What the stream lacks made good: the screen drawn whole while it has a
/// frame missing, the pages made again when a band is; begun anew when more
/// was made than the link took.
#[inline(never)]
#[optimize(size)]
fn kept_whole(
    l: &mut State,
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    pages: &mut [Page; 3],
    still: bool,
    now: u64,
) {
    let r = &mut *ls.recording;
    let failed = r.ring.failed() || r.rec.stopped().is_some();
    if failed || l.wall_id != ls.wall_id {
        said(
            r,
            now,
            if failed {
                "behind, begun again"
            } else {
                "begun again with the new wallpaper"
            },
        );
        r.live = None;
        l.id = 0;
        if l.links.take().is_some() {
            osradio::side_done();
        }
        l.due.lost(now, !failed);
        return;
    }
    let pending = r.ring.pending();
    let owes = r.rec.owes();
    let Some(live) = r.live.as_mut() else { return };
    let shade = shell.shade_open();
    live.owed |= live.shade && !shade;
    live.shade = shade;
    if live.holes && !owes {
        (live.holes, live.owed) = (false, true);
    }
    let since = now.saturating_sub(l.drawn);
    if live.owed && pending < ROOMY && (still && since > 100 || since > 500) {
        l.drawn = now;
        shell.redraw_all();
    }
    if l.bands.0 != l.bands.1 && pending == 0 && still && since > 500 {
        l.bands.1 = l.bands.0;
        pages_afresh(pages, ls);
    }
}

/// Whether a stream's screen frames wait for the link.
pub(super) fn behind(r: &Recording) -> bool {
    r.ring.pending() > FULL_ENOUGH as u64
}

/// Whether a page's band waits: it may bring every font of the page at
/// once.
pub(super) fn band_waits(r: &Recording) -> bool {
    r.ring.pending() > ROOMY
}
