//! The street map on the X51v (R477, the pick B): the loader
//! ([`rp_today::streetload`]) given the card, the radar's idle memory and
//! the one connection the covers and the radio's lists use (over Wi-Fi, or
//! the dock's relay dialing for it), a step a pass of the shell's loop.

use crate::lent::Lent;
use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_shell::Shell;
use rp_shell::street_view::{STRIP, View};
use rp_today::stream::Now;
use rp_today::streetload::{Came, Did, Loader, Net, Standing, With};

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Loader>();
static L: Lent<Loader> = Lent::new();
/// The connection's number while an answer comes over it.
static LINKS: rt::Global<Option<u32>> = rt::Global::new(None);
/// When the view wanted was first wanted, for the log (0: none is).
static SINCE: rt::Global<u64> = rt::Global::new(0);
/// The longest step since then, us.
static LONGEST: rt::Global<u32> = rt::Global::new(0);

/// The status the last answer was refused with (0: it wasn't).
static REFUSED: rt::Global<u16> = rt::Global::new(0);

/// The one connection, its number kept in the asker's own place.
pub struct Os(pub &'static rt::Global<Option<u32>>);

fn online() -> bool {
    // (as the covers': Wi-Fi, or the dock's relay dialing for it)
    crate::oswifi::is_on() || crate::osradio::is_docked()
}

impl Net for Os {
    fn online(&self) -> bool {
        online()
    }

    fn ask(&mut self, url: &[u8]) -> bool {
        REFUSED.with(|r| *r = 0);
        let links = crate::osradio::fetch(url);
        self.0.with(|l| *l = links);
        links.is_some()
    }

    fn read(&mut self, out: &mut [u8]) -> Came {
        let Some(links) = self.0.with(|l| *l) else {
            return Came::End;
        };
        match crate::osradio::fetched(links, out) {
            Some((0, Now::Connecting | Now::Playing)) => Came::Wait,
            Some((n, _)) if n > 0 => Came::Bytes(n),
            Some((_, Now::Failed(rp_today::stream::Why::Refused(s)))) => {
                REFUSED.with(|r| *r = s);
                Came::End
            }
            _ => Came::End,
        }
    }

    fn refused(&self) -> Option<u16> {
        Some(REFUSED.with(|r| *r)).filter(|&s| s > 0)
    }

    fn done(&mut self) {
        // (another has it since: not ours to close)
        if self.0.with(Option::take).is_some() {
            crate::osradio::fetch_done();
        }
    }
}

/// Whether tiles are coming (the Wi-Fi radio kept awake for them).
#[must_use]
pub fn fetching() -> bool {
    LINKS.with(|l| l.is_some())
}

/// Whether an area is being kept or let go (the radar's memory is wanted
/// with no map up).
#[must_use]
pub fn keeping(now: u64) -> bool {
    L.with_in(Loader::new_in, |l| l.keeping(online(), now))
        .unwrap_or(false)
}

/// The card's record read once there is a network, so an area a restart
/// cut short goes on with no map opened.
pub fn resume(card: &mut Option<(crate::image::Card, u32)>) {
    if !online() || card.is_none() {
        return;
    }
    let _ = L.with_in(Loader::new_in, |l| {
        if l.is_new() {
            l.read_kept(card.as_mut().map(|(c, start)| (c, *start)));
        }
    });
}

/// The radar's memory went, or the radar itself needs it.
pub fn forget() {
    let _ = L.with_in(Loader::new_in, |l| l.forget(&mut Os(&LINKS)));
}

/// The radar's parts and the card a pass works with.
pub struct Parts<'a> {
    /// The rain's view (idle while no radar is up).
    pub view: &'a mut [u32],
    /// The map's layers.
    pub layers: &'a mut [u8],
    /// 32 KB for the card's searches.
    pub scratch: &'a mut [u8],
    /// The card.
    pub card: Option<(&'a mut crate::image::Card, u32)>,
}

/// A step: `true` once the program's map was drawn (the layers are its).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn step(shell: &mut Shell, p: Parts<'_>, busy: bool, now: u64) -> bool {
    let want = shell.prog_streets().map(View::of);
    let Some((strip, room)) = p.view.split_at_mut_checked(STRIP) else {
        return false;
    };
    let layers = p.layers;
    let t0 = rt::ticks();
    let did = L.with_in(Loader::new_in, |l| {
        l.pass(
            want,
            &mut With {
                room: rp_hal_mem::words_as_bytes_mut(room),
                layers: &mut *layers,
                strip: rp_hal_mem::words_as_i32_mut(strip),
                scratch: p.scratch,
                font: &rp_today::fonts::LABEL,
                card: p.card,
                net: &mut Os(&LINKS),
                busy,
                now,
            },
        )
    });
    let took = rt::ticks().wrapping_sub(t0) / 13 * 4;
    if took > 50_000 {
        let _ = rp_logln!(RunLog, "streets: a step took {took} us at {now} ms (R477)");
    }
    let since = SINCE.with(|s| {
        if want.is_none() {
            *s = 0;
        } else if *s == 0 {
            *s = now.max(1);
        }
        *s
    });
    let longest = LONGEST.with(|l| {
        // (a view's first step starts it again)
        *l = if since == now.max(1) {
            took
        } else {
            took.max(*l)
        };
        *l
    });
    match did {
        Some(Did::Drawn(names)) => {
            if let Some(key) = shell.prog_map_key() {
                shell.prog_map_layers(key, layers);
            }
            SINCE.with(|s| *s = 0);
            let _ = rp_logln!(
                RunLog,
                "streets: drawn at {now} ms, {names} names, {} ms after they were asked for, its longest step {longest} us (R477)",
                now.saturating_sub(since)
            );
            true
        }
        Some(Did::None) => {
            shell.prog_map_failed();
            SINCE.with(|s| *s = 0);
            let _ = rp_logln!(
                RunLog,
                "streets: none to be had at {now} ms, {} ms after they were asked for (R477)",
                now.saturating_sub(since)
            );
            false
        }
        _ => false,
    }
}

/// A program's `CARDAREA` ("lat lon zoom ?", or `press`) answered into
/// `out`: its length.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn area_asked(
    words: &[u8],
    card: Option<(&mut crate::image::Card, u32)>,
    scratch: &mut [u8],
    out: &mut [u8; 32],
) -> usize {
    let mut w = words.split(|&c| c == b' ');
    let mut n = || -> Option<i32> { core::str::from_utf8(w.next()?).ok()?.parse().ok() };
    let (Some(lat), Some(lon), Some(zoom)) = (n(), n(), n()) else {
        return 0;
    };
    let zoom = zoom.clamp(0, 16) as u8;
    let v = View::of(rp_app::MapAsk { lat, lon, zoom });
    let press = words.ends_with(b" press");
    let stands = L.with_in(Loader::new_in, |l| {
        if press {
            l.keep_or_let_go(v, card, scratch);
        }
        l.standing(v)
    });
    if press {
        let _ = rp_logln!(RunLog, "streets: the area's key pressed: {stands:?} (R477)");
    }
    let l = rp_weather::Line::new();
    let l = match stands {
        Some(Standing::Free(true)) => l.push(b"free"),
        Some(Standing::Part(..)) if !online() => l.push(b"waits"),
        Some(Standing::Part(n, of)) => l.push(b"part ").num(n as i32).push(b" ").num(of as i32),
        Some(Standing::Whole) => l.push(b"kept"),
        Some(Standing::Going) => l.push(b"going"),
        Some(Standing::Free(false)) | None => l.push(b"none"),
    };
    let b = l.as_bytes();
    let n = b.len().min(out.len());
    out[..n].copy_from_slice(&b[..n]);
    n
}
