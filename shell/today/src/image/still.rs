//! The 2700G asleep on a still screen (R659, ADR-0031's amendment "2700G
//! asleep", docs/design/2700g-asleep.md). Test builds only
//! (`RP_STILL_SLEEP`) until the X51v has shown what it saves and that the
//! memory never refuses to wake.
//!
//! Rule 0: Windows Mobile's thread looks every ten seconds whether the
//! chip was idle. The loop knows it here, at its one sleep: the chip sleeps
//! exactly as long as the loop does and is awake before the next pass, so
//! no code of a pass can ever meet it asleep.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_mbx_display::dark;
use rp_drv_mbx_display::memsleep::{self, Refused};
use rp_hal_api::RegisterBus as _;
use rp_hal_x51v::savings;

/// Asked for by its own switch, whatever the card says of the last start.
const FORCED: bool = option_env!("RP_STILL_SLEEP").is_some();
/// Built in only with the crash path that wakes the chip ([`CLOCK_TOP`]'s).
pub(super) const ON: bool = savings::built(savings::CHIP, FORCED) && CLOCK_TOP;
/// The check's build (`RP_STILL_SLEEP=2`): the chip's window closed to the
/// processor while it sleeps, and its memory summed before and after.
///
/// Rule 0: the textbook check looks at the screen after a wake. A thread
/// that reads the memory asleep, or a picture lost that isn't on screen
/// yet, passes it; here the first stops with its address and the second is
/// a `BAD` line that says where.
const CHECK: bool = ON
    && matches!(option_env!("RP_STILL_SLEEP"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
/// What else rests while the chip's memory sleeps, in the OS itself
/// (`RP_STILL_DEEPER=1`: its 2D and 3D cores; `2`, and a kit: its core PLL
/// too; `0`: neither). A PLL that once does not lock again is left alone ([`draws::extra`]).
pub(super) const DEEPER: u8 = match option_env!("RP_STILL_DEEPER") {
    Some(v) if ON && v.len() == 1 && v.as_bytes()[0] == b'1' => rp_today::draws::CORES,
    Some(v) if ON && v.len() == 1 && v.as_bytes()[0] == b'2' => {
        rp_today::draws::CORES | rp_today::draws::PLL
    }
    None if ON && savings::KIT & savings::CHIP != 0 => {
        rp_today::draws::CORES | rp_today::draws::PLL
    }
    _ => 0,
};
/// The shown picture's bytes (480 x 640, RGB565).
const PICTURE: usize = 480 * 640 * 2;
/// The memory that sleeps is summed a piece of this size each time (all of
/// it every 62 sleeps; whole, it would take most of a second).
const PIECE: usize = 256 << 10;
/// The next piece's place ([`CHECK`]).
static NEXT: rt::Global<usize> = rt::Global::new(memsleep::ON_DIE_END);

/// The words from `at` on, summed so that a word lost, changed or moved
/// shows (FNV-1a, a word at a time).
fn sum(mem: &Vram, at: usize, bytes: usize) -> u32 {
    (at..at + bytes).step_by(4).fold(0x811C_9DC5, |h, a| {
        (h ^ rp_vram_map::LocalMem::load(mem, a).unwrap_or(0)).wrapping_mul(0x0100_0193)
    })
}

/// The shortest sleep worth it: both ways are a small part of it.
const LEAST: u32 = 50 * TICKS_MS;
/// A word in the log at most this often.
const SAY: u32 = 60_000 * TICKS_MS;
/// The check's own pace, for [`QUICK_FOR`] after a frame: its pages are looked
/// at for 8 s. Never on a screen at rest: each word is a card write, and one
/// every 2 s kept the voltage up through every rest it was to be seen low in
/// (2026-12-28: 15 ms of a minute's clock).
const QUICK: u32 = 2_000 * TICKS_MS;
const QUICK_FOR: u32 = 6_500 * TICKS_MS;
/// After a sleep or a way back that failed, the chip stays awake for good:
/// a fault is for the log, never for the owner to feel.
static GIVEN_UP: rt::Global<bool> = rt::Global::new(false);

/// While asleep: `MSC1`, `SYSCLKSRC` and `MBXCLK` as they were, for
/// [`rescue`] (`MSC1` is never 0 awake; 0: nothing to do).
static ASLEEP: rt::Global<(u32, u32, u32)> = rt::Global::new((0, 0, 0));

struct Tally {
    since: u32,
    naps: u32,
    asleep: u32,
    /// The longest both ways together (ticks).
    ways: u32,
    lost: u32,
    /// Left awake: the picture elsewhere, a film or the cursor on.
    picture: u32,
    overlay: u32,
}

static TALLY: rt::Global<Tally> = rt::Global::new(Tally {
    since: 0,
    naps: 0,
    asleep: 0,
    ways: 0,
    lost: 0,
    picture: 0,
    overlay: 0,
});

/// The loop's sleep `wait`, of `ticks`, with the chip asleep meanwhile if
/// the screen is `still` and the sleep long enough. `gfx` is held for the
/// whole sleep: nothing else can touch the chip through it.
#[inline(never)]
pub(super) fn asleep<R>(
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    still: bool,
    ticks: u32,
    wait: impl FnOnce() -> R,
) -> R {
    let may = still && savings::on(savings::CHIP, FORCED);
    if !may || ticks < LEAST || GIVEN_UP.with(|g| *g) {
        return wait();
    }
    // The film's thread has its own handle on the chip and uses it with a
    // film open; the plane is lent to it from before that until after.
    if gfx.plane_lent() {
        TALLY.with(|t| t.overlay += 1);
        say_tally();
        return wait();
    }
    let front = gfx.two_d().front();
    let shown = if CHECK {
        sum(gfx.two_d().parts().1, front, PICTURE)
    } else {
        0
    };
    if !gfx.two_d().rest_on_screen_0() {
        let now = gfx.two_d().front();
        if CHECK && now != front && sum(gfx.two_d().parts().1, now, PICTURE) != shown {
            let _ = rp_logln!(
                RunLog,
                "still: BAD moved to the chip's own memory, the picture is not the same"
            );
        }
        TALLY.with(|t| t.picture += 1);
        say_tally();
        return wait();
    }
    let (engine, mem) = gfx.two_d().parts();
    let regs = &mut engine.regs;
    let mut msc1 = rp_hal_pxa27x::diag::msc1();
    let piece = NEXT.with(|n| *n);
    let kept = if CHECK { sum(mem, piece, PIECE) } else { 0 };
    let was = (
        msc1,
        regs.read32(rp_drv_mbx_display::clock::SYSCLKSRC),
        regs.read32(rp_drv_mbx_display::clock::MBXCLK),
    );
    ASLEEP.with(|a| *a = was);
    let t0 = rt::ticks();
    let slow = || {
        msc1 = rp_hal_pxa27x::diag::msc1();
        let c = memsleep::SLOW_CS3;
        let _ = rp_hal_pxa27x::diag::set_cs3_vlio(c.0, c.1, c.2);
        let _ = rp_hal_pxa27x::diag::set_cs2_half(memsleep::SLOW_CS2);
    };
    let touch = || {
        let _ = core::hint::black_box(rp_vram_map::LocalMem::load(mem, memsleep::ON_DIE_END));
    };
    // The panel dark: the memory the picture is in sleeps too, first, while
    // the display's registers can still be written (R1400).
    let on_die = if draws::chip_off() {
        dark::hide(regs, rt::delay_us);
        match dark::nap(regs, LAGS.with(|l| *l), rt::delay_us) {
            Ok(n) => Some(n),
            Err(why) => {
                let _ = rp_logln!(RunLog, "still: BAD the memory on the chip: {why:?}");
                return wait();
            }
        }
    } else {
        None
    };
    let t_die = rt::ticks();
    let slept = match &on_die {
        Some(n) => memsleep::sleep_dark(regs, n, touch, slow, rt::delay_us),
        None => memsleep::sleep(regs, MBX_VRAM_SIZE as usize, touch, slow, rt::delay_us),
    };
    let mut chip = match slept {
        Ok(chip) => chip,
        Err(why) => {
            ASLEEP.with(|a| *a = (0, 0, 0));
            match why {
                Refused::Picture => TALLY.with(|t| t.picture += 1),
                Refused::Overlay => TALLY.with(|t| t.overlay += 1),
                Refused::Status(s) => give_up("would not sleep", s),
            }
            on_die_up(on_die, regs, t_die);
            return wait();
        }
    };
    let down = chip.took;
    let t1 = rt::ticks();
    // The two more (R659, [`DEEPER`] or the measuring run's state): the PLL nothing runs from now, then the
    // cores. A crash meanwhile finds the slow clock and the slow bus to go on
    // with, never a clock that is off.
    let extra = draws::extra();
    let pll = if extra & rp_today::draws::PLL != 0 {
        let pll = chip.pll_off(rt::delay_us).map(|(was, stat)| {
            draws::pll_stat(stat);
            was
        });
        if pll.is_some() {
            ASLEEP.with(|a| *a = (rp_hal_pxa27x::diag::msc1(), 1, was.2));
        }
        pll
    } else {
        None
    };
    let cores = extra & rp_today::draws::CORES != 0;
    draws::napped(
        if pll.is_some() {
            rp_today::draws::PLL
        } else {
            0
        } | if cores { rp_today::draws::CORES } else { 0 },
    );
    let (r, fenced) = {
        let stopped = cores.then(|| chip.stop_cores());
        // Closed for the wait alone: the PLL and the cores are turned through the
        // same window, by us, on either side of it.
        let fenced = CHECK && rp_hal_pxa27x::diag::close_2700g(true);
        // (`emu-still`'s proof that the fence bites: a touch on purpose)
        // (the fault's line gives the code's address, not the memory's: said
        // before it, so every other image's crash path stays as small)
        if fenced && option_env!("RP_STILL_TOUCH").is_some() {
            let _ = rp_logln!(
                RunLog,
                "still: the touch on purpose, at {:#x}",
                memsleep::ON_DIE_END
            );
            let _ = core::hint::black_box(rp_vram_map::LocalMem::load(mem, memsleep::ON_DIE_END));
            let _ = rp_logln!(RunLog, "still: BAD the touch on purpose was not stopped");
        }
        let done = wait();
        if fenced {
            rp_hal_pxa27x::diag::close_2700g(false);
        }
        if let Some(stopped) = stopped {
            stopped.resume();
        }
        (done, fenced)
    };
    let locked = pll.is_none_or(|p| match chip.pll_on(p, rt::delay_us) {
        Some(us) => {
            draws::locked(us);
            true
        }
        None => false,
    });
    let t2 = rt::ticks();
    let up = chip.wake(
        || {
            if locked {
                rp_hal_pxa27x::diag::put_msc1(msc1);
            }
        },
        rt::delay_us,
    );
    if !locked {
        draws::never_locked();
    }
    ASLEEP.with(|a| *a = (0, 0, 0));
    let t3 = rt::ticks();
    on_die_up(on_die, regs, t_die);
    match up {
        Ok(up) => {
            draws::slept(t2.wrapping_sub(t1));
            tally(
                t2.wrapping_sub(t1),
                t1.wrapping_sub(t0) + t3.wrapping_sub(t2),
                down.rewrites + up.rewrites,
            );
        }
        Err(s) => give_up("did not say it woke", s),
    }
    if CHECK {
        for (what, at, bytes, before) in [
            ("the picture shown", front, PICTURE, shown),
            ("the memory", piece, PIECE, kept),
        ] {
            if sum(mem, at, bytes) != before {
                let _ = rp_logln!(
                    RunLog,
                    "still: BAD {what} at {at:#x} is not as it was before the sleep"
                );
            }
        }
        let end = MBX_VRAM_SIZE as usize;
        NEXT.with(|n| {
            // (the last piece ends where the memory does)
            *n = if *n + PIECE < end {
                (*n + PIECE).min(end - PIECE)
            } else {
                memsleep::ON_DIE_END
            };
        });
        if !fenced {
            let _ = rp_logln!(RunLog, "still: BAD the chip's window was not closed");
        }
    }
    r
}

/// The status of the memory on the chip is known to lag ([`dark::Nap::wake`]).
static LAGS: rt::Global<bool> = rt::Global::new(false);

/// The memory on the chip awake again, the local memory being so.
fn on_die_up(nap: Option<dark::Nap>, regs: &mut rp_hal_pxa27x::Mmio, from: u32) {
    let Some(nap) = nap else { return };
    let known = LAGS.with(|l| *l);
    let woke = nap.wake(regs, known, rt::delay_us);
    draws::slept_on_die(rt::ticks().wrapping_sub(from));
    match woke {
        Ok(w) if w.fetched && !known => {
            LAGS.with(|l| *l = true);
            let _ = rp_logln!(
                RunLog,
                "still: the memory on the chip was awake, its status only said so once the picture was fetched ({} writes made again)",
                w.lost
            );
        }
        Ok(_) => {}
        Err(s) => give_up(
            "on the chip did not say it woke, nor with the picture fetched",
            s,
        ),
    }
}

#[cold]
#[inline(never)]
fn give_up(what: &str, s: memsleep::Stuck) {
    GIVEN_UP.with(|g| *g = true);
    let _ = rp_logln!(
        RunLog,
        "still: BAD the 2700G's memory {what} (status {:x}, asked {:x}); awake from here on",
        s.status,
        s.asked
    );
}

fn tally(asleep: u32, ways: u32, lost: u32) {
    TALLY.with(|t| {
        t.naps += 1;
        t.asleep = t.asleep.wrapping_add(asleep);
        t.ways = t.ways.max(ways);
        t.lost += lost;
    });
    say_tally();
}

/// The tally in the log when it is due, after a refusal too: said by the
/// sleeps alone, a chip kept awake said nothing (2026-12-30).
fn say_tally() {
    let now = rt::ticks();
    let said = TALLY.with(|t| {
        let quick = CHECK && now.wrapping_sub(FRAME_AT.with(|f| *f)) < QUICK_FOR;
        if now.wrapping_sub(t.since) < if quick { QUICK } else { SAY } || draws::quiet() {
            return None;
        }
        t.since = now;
        let n = (t.naps, t.asleep, t.ways, t.lost, t.picture, t.overlay);
        (t.naps, t.asleep, t.ways, t.lost, t.picture, t.overlay) = (0, 0, 0, 0, 0, 0);
        Some(n)
    });
    if let Some((naps, asleep, ways, lost, picture, overlay)) = said {
        let _ = rp_logln!(
            RunLog,
            "still: the 2700G asleep {naps} times, {} ms in all; both ways at most {} us; writes made again {lost}; left awake: picture {picture}, film or cursor {overlay}",
            asleep / TICKS_MS,
            ways / 13 * 4
        );
    }
}

/// On a crash: the chip awake before anything reads the display's
/// registers.
pub(super) fn rescue() {
    if CHECK {
        rp_hal_pxa27x::diag::close_2700g(false);
    }
    let (msc1, source, mbxclk) = ASLEEP.with(|a| core::mem::replace(a, (0, 0, 0)));
    if msc1 == 0 {
        return;
    }
    if let Some((mut regs, _)) = rp_hal_x51v::devices::emergency_mbx() {
        memsleep::rescue(
            &mut regs,
            source,
            mbxclk,
            || rp_hal_pxa27x::diag::put_msc1(msc1),
            rt::delay_us,
        );
    }
}
