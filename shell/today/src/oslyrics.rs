//! A song's lyrics looked for online on the X51v (finding 47): the loader
//! ([`rp_today::lyricload`]) given the card, the answers' room and the one
//! connection the covers and Weather's hours use, a step a pass of the
//! shell's loop. Music asks for them with the song's own (`CARDLYRICS`).

use crate::lent::Lent;
use rp_hal_pxa27x::rt;
use rp_hal_x51v::devices::RunLog;
use rp_player::cardfiles::{Kept, lyrics_kept, lyrics_key};
use rp_shell::Shell;
use rp_today::lyricload::{Did, Loader, Stands, With};

/// What it is lent ([`crate::lent`]).
pub const LENT: usize = crate::lent::needs::<Loader>();
static L: Lent<Loader> = Lent::new();
static LINKS: rt::Global<Option<u32>> = rt::Global::new(None);
/// The day's number, as the last pass had it.
static TODAY: rt::Global<u32> = rt::Global::new(0);

/// Said that found lyrics could not be kept.
static TOLD: rt::Global<bool> = rt::Global::new(false);

fn kept_words(kept: Result<(), &'static str>) -> &'static str {
    match kept {
        Ok(()) => "kept",
        Err("the card is full") => "NOT kept (full)",
        Err(_) => "NOT kept (refused)",
    }
}

/// Whether they are coming (the Wi-Fi radio kept awake for them).
#[must_use]
pub fn fetching() -> bool {
    LINKS.with(|l| l.is_some())
}

/// The song by `artist` called `title`, `secs` long: whether its lyrics are
/// being looked for (nothing need be read then).
pub fn looking(artist: &[u8], title: &[u8], secs: u32) -> bool {
    let key = lyrics_key(artist, title, secs);
    L.with(Loader::new, |l| l.stands(key)) == Some(Stands::Looking)
}

/// Its lyrics as kept on the card into `out`, or looked for: their length.
///
/// # Errors
/// `looking`: ask again soon; `away`: later, there is no network.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn wanted(
    card: &mut crate::image::Card,
    start: u32,
    (artist, title, secs): (&[u8], &[u8], u32),
    out: &mut [u8],
) -> Result<usize, &'static str> {
    if artist.trim_ascii().is_empty() || title.trim_ascii().is_empty() {
        return Ok(0);
    }
    // (its length is known once it plays)
    if secs == 0 {
        return Err("away");
    }
    let key = lyrics_key(artist, title, secs);
    match lyrics_kept(card, start, key, TODAY.with(|t| *t), out) {
        Kept::Words(n) => return Ok(n),
        Kept::Nobody => return Ok(0),
        Kept::Unknown => {}
    }
    L.with(Loader::new, |l| {
        match l.stands(key) {
            Stands::Nobody => return Ok(0),
            // (a full card: shown from where they came in; gone from there,
            // looked for again the next time)
            Stands::Held => {
                return crate::osradio::with_body(|room| l.held(room, out)).ok_or("away");
            }
            // (said once, so that the player waits longer; asked anew, every
            // answer was `looking` and the next ask a second on, for ever)
            Stands::Away => {
                l.let_go();
                return Err("away");
            }
            _ => {}
        }
        l.ask(artist, title, secs);
        Err("looking")
    })
    .unwrap_or(Err("away"))
}

/// A step.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn step(
    shell: &mut Shell,
    card: &mut Option<(crate::image::Card, u32)>,
    scratch: &mut [u8],
    busy: bool,
    now: u64,
) {
    TODAY.with(|t| *t = shell.today_days() as u32);
    let today = TODAY.with(|t| *t);
    if L.with(Loader::new, |l| l.idle()) != Some(false) {
        return;
    }
    let did = crate::osradio::with_body(|room| {
        L.with(Loader::new, |l| {
            l.pass(&mut With {
                card: card.as_mut().map(|(c, start)| (c, *start)),
                net: &mut crate::osstreets::Os(&LINKS),
                room,
                scratch,
                busy,
                today,
                now,
            })
        })
    });
    // Said once a run: every song after it would say the same.
    if let Some(Did::Came(_, _, Err(why))) = did
        && !TOLD.with(|t| core::mem::replace(t, true))
    {
        shell.tell(if why == "the card is full" {
            "Lyrics not kept: the card is full"
        } else {
            "Lyrics not kept: the card refused them"
        });
    }
    let _ = match did {
        None | Some(Did::Nothing) => return,
        Some(Did::Asked) => rp_logln!(RunLog, "lyrics: looked for online at {now} ms"),
        Some(Did::Came(n, ms, kept)) => rp_logln!(
            RunLog,
            "lyrics: found online, {n} bytes in {ms} ms, {} on the card",
            kept_words(kept)
        ),
        Some(Did::Nobody(kept)) => rp_logln!(
            RunLog,
            "lyrics: nobody has them at {now} ms, {} on the card",
            kept_words(kept)
        ),
        Some(Did::Away) => rp_logln!(RunLog, "lyrics: no answer online at {now} ms"),
    };
}
