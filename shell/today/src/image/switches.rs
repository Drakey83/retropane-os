//! The card slots, watched once a pass (`rp_drv_switches`): a card out of
//! its slot is not written, the same one back goes on (R740, R1168).
//!
//! Rule 0. Windows Mobile unmounts at once and mounts what comes as new, so
//! a file open across a card lifted by a pocket is lost, and Linux drops the
//! device the same way. Ours goes on where it was once it has looked at the
//! card itself, and touches no other.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_switches::{SD_LOCK_GPIO, Slot};
use rp_hal_x51v::board::{CF_DETECT, SD_DETECT};

/// Both slots' lines watched by the interrupt layer, from the first card
/// taken on. (The GPIO block's own edge latch is no use here: that layer
/// clears and disarms every edge of a pin nobody claimed, so a card changed
/// during a game would have gone unseen, R1168.)
static WATCHED: rt::Global<bool> = rt::Global::new(false);

pub(super) fn watch() {
    if WATCHED.with(|w| core::mem::replace(w, true)) {
        return;
    }
    for pin in [SD_DETECT, CF_DETECT] {
        if !rt::watch_gpio(pin) {
            let _ = rp_logln!(RunLog, "card slots: GPIO{pin} can't be watched");
        }
    }
    rp_hal_x51v::devices::ask_cf_left(|| rt::gpio_moved(CF_DETECT));
}

/// Whether `card`'s slot moved and hasn't been looked at since: asked
/// before every read and write.
pub(super) fn moved(card: &Card) -> bool {
    rt::gpio_moved(match card {
        Card::Sd(_) => SD_DETECT,
        Card::Cf(_) => CF_DETECT,
    })
}

/// Whether the SD slot's line moved since this was last asked.
fn sd_edge() -> bool {
    rt::gpio_moved(SD_DETECT) && rt::watch_gpio(SD_DETECT)
}

/// The pictures kept only on the card that left let go, `cf` or the SD one:
/// its file may hold another device's by the time it is back.
fn frozen_gone(shell: &Shell, cf: bool) {
    let was = FROZEN_CARD.with(|f| {
        let was = f.0.is_some_and(|(_, _, on_cf)| on_cf == cf);
        if was {
            (f.0, f.1) = (None, false);
        }
        was
    });
    if was && let Some(z) = shell.frozen() {
        z.card_gone();
    }
}

/// The slots as last read.
#[derive(Default)]
pub(super) struct Switches {
    slot: Slot,
    /// The CompactFlash slot, by the CPLD's line.
    cf: Slot,
    /// A card came into the SD slot, not started yet.
    sd_came: bool,
}

impl Switches {
    /// Whether the SD card must not be written.
    pub(super) const fn no_writes(&self) -> bool {
        self.slot.no_writes()
    }

    /// Whether a card came into the SD slot since this was last asked.
    pub(super) const fn sd_came(&mut self) -> bool {
        core::mem::replace(&mut self.sd_came, false)
    }

    /// The card in the SD slot is the one the system started with.
    pub(super) const fn sd_known(&mut self) {
        self.slot.known();
    }

    /// Straight after a game, before anything is written: whether the SD
    /// card moved in its slot meanwhile (the pass then finds out which is
    /// in).
    pub(super) fn sd_moved(&mut self, now_ms: u64, gpio: &rp_audio_x51v::SharedGpio) -> bool {
        let edge = sd_edge();
        let level = gpio.borrow_mut().read(SD_DETECT);
        let _ = self.slot.update(now_ms as u32, level, edge);
        edge
    }

    /// Whether the next look is due in a few milliseconds.
    pub(super) const fn soon(&self) -> bool {
        self.slot.busy() || self.cf.busy()
    }
}

/// The CompactFlash slot looked at, before anything uses its card: once the
/// card has left it (or, `after_game`, once another volume is in there),
/// that slot is left alone until a restart. A card put in answers at once,
/// with no address to forget as an SD card has, so what the system writes by
/// its place would land in another card's files (R740: nothing looked).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn cf_watch(
    ls: &mut Loop<'static>,
    now_ms: u64,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    shell: &Shell,
    after_game: bool,
) -> Option<&'static str> {
    if CF_OUT.with(|o| *o) {
        return None;
    }
    // its own line stays high from a removal on, whatever is put in after
    // (docs/hw/cf.md), so one changed while the OS slept is seen too; a
    // slot empty at the start has no card to lose
    let moved = rt::gpio_moved(CF_DETECT)
        && rp_hal_x51v::cardsink::current().is_some_and(|s| s.cf_sectors > 0);
    let seen = super::radios::cpld_of(audio, &mut ls.spare_cpld).and_then(|c| c.cf_seen());
    let left = moved
        || seen.is_some_and(|seen| {
            let left = ls.switches.cf.left_now(!seen);
            let _ = ls.switches.cf.update(now_ms as u32, !seen, false);
            left
        });
    let other = after_game
        && ls.cf.as_mut().is_some_and(|(c, start)| {
            forget_sectors();
            let blocks = c.cf_sectors();
            let now = rp_today::cardback::seen(c, *start, blocks);
            now.is_none() || now != CF_WAS.with(|w| *w)
        });
    if !left && !other {
        return None;
    }
    CF_OUT.with(|o| *o = true);
    rp_hal_x51v::cardsink::cf_gone();
    let used = ls.cf.take().is_some();
    ls.swap_place = ls.swap_place.filter(|s| s.1 == 0);
    frozen_gone(shell, true);
    forget_sectors();
    rp_fat::card_left();
    let _ = rp_logln!(
        RunLog,
        "CF slot: the card out at {now_ms} ms (in use: {used}): left alone until a restart"
    );
    Some("CF card out")
}

/// The card that came into the SD slot, started where the last one was
/// ([`rp_today::cardback`]): the same one goes on as if it had never left;
/// any other is not touched, and the user is told.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn sd_back(
    ls: &mut Loop<'static>,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    now_ms: u64,
) -> &'static str {
    let t0 = rt::ticks();
    let Some((Card::Sd(c), start)) = card.take() else {
        // none at the start: the controller was never taken over
        return "Restart to use card";
    };
    // a recording under way ends (its place was claimed before the card
    // left), and nothing found on the card before is gone by
    rec_stop(&mut *ls.recording, &mut None, shell, now_ms);
    ls.recording.ahead = rp_today::rec::Ahead::new();
    places_gone();
    frozen_gone(shell, false);
    // a stage from before is free space a PC may have filled
    rp_fat::card_left();
    SENT.with(|s| *s = false);
    forget_sectors();
    // the card has just had power from the slot's contacts: the loader's wait
    // for it, proven on the X51v
    rt::delay_us(10_000);
    let (c, failed) = c.restart();
    let was = SD_WAS.with(|w| *w);
    let blocks = c.blocks();
    // (read as the shell's card, by its one door: the driver's own type
    // would bring a second copy of the file systems, 5 KB)
    let mut c = Card::Sd(c);
    let now = first_volume(&mut c).and_then(|at| rp_today::cardback::seen(&mut c, at, blocks));
    let mut held = [("", 0u32); 5];
    let mut n = 0;
    let mut hold = |path, lba: Option<u32>| {
        if let Some(lba) = lba {
            held[n] = (path, lba);
            n += 1;
        }
    };
    hold(rp_today::syscard::PATH, ls.sys.kept.map(|k| k.lba));
    let faces = ls.face_card.flatten().map(|k| k.lba);
    hold(rp_today::facecard::PATH, faces);
    for k in 0..2 {
        let at = ls.org.as_ref().map(|o| o.lba[k]);
        hold(rp_today::organiser::PATHS[k], at);
    }
    let swap = ls.swap_place.filter(|s| s.1 == 0).map(|s| s.0.lba);
    hold(rp_today::swapfile::PATH, swap);
    let log = rp_hal_x51v::cardsink::current().map_or(0, |s| s.files[0].lba);
    let logs = (
        rp_hal_x51v::cardlog::SLOTS,
        rp_hal_x51v::cardlog::slot_path as _,
    );
    let said = match failed {
        Some(e) => Err(e.name()),
        None => rp_today::cardback::same(&mut c, (was, now), &held[..n], (log, logs)),
    };
    // the same files, but written by another device meanwhile (R1168)
    let said = said.and_then(|()| {
        let ours = ls
            .sys
            .kept
            .is_none_or(|k| rp_today::syscard::stands(&mut c, &k))
            && match (ls.org.as_ref(), shell.pim()) {
                (Some(f), Some(s)) => rp_today::organiser::stands(&mut c, f, s),
                _ => true,
            };
        ours.then_some(())
            .ok_or("ours, but changed in another device")
    });
    let Card::Sd(sd) = &mut c else {
        return "Restart to use card";
    };
    if said.is_ok() {
        ls.switches.sd_known();
        // records changed meanwhile go to the card now, not at the minute
        if let Some(s) = shell.pim() {
            s.retry();
        }
        sd.set_read_only(ls.switches.no_writes());
        let id = sd.identity();
        rp_hal_x51v::cardsink::sd_back(id.rca, id.high_capacity, id.wide, id.blocks);
    } else {
        sd.shut();
    }
    if said.is_ok() {
        forget_sectors();
        let _ = find_places(&mut c, start);
    }
    *card = Some((c, start));
    let _ = rp_logln!(
        RunLog,
        "SD slot: the card {} ({} files looked at) in {} us",
        match said {
            Ok(()) => "is the same, and goes on",
            Err(e) => e,
        },
        n,
        rt::ticks().wrapping_sub(t0) / 13 * 4
    );
    match (said, failed) {
        (Ok(()), _) => "SD card back",
        (_, Some(_)) => "SD card didn't start",
        _ => "Restart to use card",
    }
}

/// One look at the SD slot: its card in or out, and the card's lock tab.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn slots_pass(
    sw: &mut Switches,
    now_ms: u64,
    gpio: &rp_audio_x51v::SharedGpio,
    shell: &mut Shell,
) -> bool {
    let now = now_ms as u32;
    let (level, lock, edge) = {
        watch();
        // (the edge first: one after it is the next pass's)
        let edge = sd_edge();
        let mut g = gpio.borrow_mut();
        (g.read(SD_DETECT), g.read(SD_LOCK_GPIO), edge)
    };
    let mut told = false;
    if let Some(came) = sw.slot.update(now, level, edge) {
        // A card that left has forgotten its address, and the one that
        // comes may be another: nothing is written to it until `sd_back`
        // has started it and knows it (R740).
        let _ = rp_logln!(
            RunLog,
            "SD slot: the card {} (lock tab {}) at {now_ms} ms",
            if came { "in" } else { "out" },
            u8::from(lock)
        );
        if came {
            sw.sd_came = true;
        } else {
            shell.tell("SD card out");
            told = true;
        }
    }
    if let Some(on) = sw.slot.tab(now, lock) {
        let _ = rp_logln!(
            RunLog,
            "SD slot: the lock tab {} at {now_ms} ms",
            if on { "locked" } else { "open" }
        );
        if on {
            shell.tell("SD card locked");
            told = true;
        }
    }
    told
}
