//! The buttons and switches off the keypad (`rp_drv_switches`): the power
//! button, the hold switch, the battery's latch and the headset's button,
//! read once a pass and acted on here.
//!
//! Rule 0. On Windows Mobile the power button is the only way to put the
//! light out, and it stops the music with everything else. Ours puts the
//! screen out and lets a song, an alarm or a download go on; the program
//! buttons and power bring it back, a pocket's touch doesn't. Sleep proper
//! (`docs/hw/clocks.md`) takes this same door once it is proven.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_cpld::light::Light;
use rp_drv_switches::{
    ATTACHED_GPIOS, CORD_GPIO, Cord, Dock, HOLD_GPIO, Heard, Hold, IR_OFF_GPIO, LATCH_REG, Latch,
    POWER_GPIO, Pair, Power, PowerAct, SD_LOCK_GPIO, Slot,
};
use rp_hal_x51v::board::{CF_DETECT, SD_DETECT};

/// The four board writes known only from Dell's code, each in a build of its
/// own until `rp-boardbit` has shown its bit on the X51v: on 2026-10-16 a
/// neighbour of two of them, cleared, hung the bus and ended at Dell's
/// restore screen (docs/hw/cpld.md).
mod shown {
    /// The notification light (CPLD `0x1A` bit 3, `0x10` bits 8-11 and 15).
    pub const LIGHT: bool = option_env!("RP_TODAY_LIGHT").is_some();
    /// The serial port joined to the dock connector (CPLD `0x14` bit 2).
    pub const DOCK_PORT: bool = option_env!("RP_TODAY_DOCK_PORT").is_some();
    /// The SD slot's power off with no card (CPLD `0x16` bit 0).
    pub const SD_POWER: bool = option_env!("RP_TODAY_SD_POWER").is_some();
    /// The infrared part off (GPIO81).
    pub const IR_OFF: bool = option_env!("RP_TODAY_IR_OFF").is_some();
}

/// Both slots' lines and the power button's watched by the interrupt
/// layer, from the first card taken on. (The GPIO block's own edge latch is
/// no use here: that layer clears and disarms every edge of a pin nobody
/// claimed, so a card changed during a game would have gone unseen, R1168.)
static WATCHED: rt::Global<bool> = rt::Global::new(false);

pub(super) fn watch() {
    if WATCHED.with(|w| core::mem::replace(w, true)) {
        return;
    }
    for pin in [SD_DETECT, CF_DETECT, POWER_GPIO] {
        if !rt::watch_gpio(pin) {
            let _ = rp_logln!(RunLog, "switches: GPIO{pin} can't be watched");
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

/// Whether watched `pin` moved since this was last asked. Asked before its
/// level is read: a move after it is the next pass's.
fn edge(pin: u8) -> bool {
    rt::gpio_moved(pin) && rt::watch_gpio(pin)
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

/// The switches as last read.
#[derive(Default)]
pub(super) struct Switches {
    power: Power,
    pair: Pair,
    hold: Hold,
    latch: Latch,
    cord: Cord,
    /// The sound chip kept awake for the cord's next press.
    heard: Heard,
    slot: Slot,
    dock: Dock,
    /// The CompactFlash slot, by the CPLD's line.
    cf: Slot,
    /// A card came into the SD slot, not started yet.
    sd_came: bool,
    /// The switches' first pass is done.
    armed: bool,
    /// Hold said once for this slide of the switch.
    told: bool,
    /// What the notification light shows (`None`: not set yet, so what
    /// Windows Mobile left on it goes at the start).
    light: Option<Light>,
    /// An alarm rang and nobody has touched the device since (the input's
    /// time as it rang).
    rang: Option<u64>,
}

impl Switches {
    /// Whether touches go nowhere: hold on, or the device off.
    pub(super) fn no_touch(&self, shell: &Shell) -> bool {
        self.hold.on() || shell.is_off()
    }

    /// Whether the SD card must not be written.
    pub(super) const fn no_writes(&self) -> bool {
        self.slot.no_writes()
    }

    /// Whether the SD card's own lock tab is on.
    pub(super) const fn locked(&self) -> bool {
        self.slot.locked()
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
        let edge = edge(SD_DETECT);
        let level = gpio.borrow_mut().read(SD_DETECT);
        let _ = self.slot.update(now_ms as u32, level, edge);
        edge
    }

    /// After a game, whose way out is power held: that press is the game's.
    pub(super) fn after_game(&mut self, now_ms: u64, gpio: &rp_audio_x51v::SharedGpio) {
        let _ = edge(POWER_GPIO);
        self.power
            .taken(now_ms as u32, gpio.borrow_mut().read(POWER_GPIO));
    }

    /// Whether the next look is due in a few milliseconds.
    pub(super) const fn soon(&self) -> bool {
        self.power.is_down()
            || self.cord.busy()
            || self.dock.busy()
            || self.slot.busy()
            || self.cf.busy()
    }
}

/// The notification light: blinking from an alarm until the device is
/// touched, or while the battery is low off the dock.
///
/// Rule 0: Windows Mobile's stops with the notice's bubble; an alarm that
/// rang out in an empty room left no trace. Ours blinks until someone is
/// there. `rang`: one came up this pass; `input_ms`: the last touch or key.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn light_pass(
    sw: &mut Switches,
    now_ms: u64,
    rang: bool,
    input_ms: u64,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &mut Option<rp_audio_x51v::BoardCpld>,
    shell: &Shell,
) {
    if rang {
        sw.rang.get_or_insert(input_ms);
    } else if sw.rang.is_some_and(|at| at != input_ms) {
        sw.rang = None;
    }
    let low = shell
        .battery()
        .is_some_and(|b| !b.docked && b.level <= rp_shell::BATTERY_LOW);
    let want = Light::of(sw.rang.is_some(), low);
    if shown::LIGHT
        && sw.light != Some(want)
        && let Some(c) = super::radios::cpld_of(audio, spare_cpld)
    {
        c.set_light(want);
        sw.light = Some(want);
        let _ = rp_logln!(RunLog, "light: {want:?} at {now_ms} ms");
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
    games::card_moved(1, false);
    files::card_moved(1);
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
/// any other is a visitor, its files there for the user, and what the system
/// keeps on its own card waits for that one.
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
    // the slot's power has just come on: the loader's wait for it, proven
    // on the X51v
    rt::delay_us(10_000);
    let (c, failed) = c.restart();
    let was = SD_WAS.with(|w| *w);
    // (the last one may have been a visitor)
    let last = VISIT.with(core::mem::take);
    let start = was.map_or(start, |w| w.start);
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
    // another card, or ours changed elsewhere: a visitor
    let visitor = now.filter(|_| said.is_err() && blocks <= rp_today::cardback::MOST);
    let mut start = start;
    if said.is_ok() {
        ls.switches.sd_known();
        if ls.face_card == Some(None) {
            // asked for while a visitor was in
            ls.face_card = None;
        }
        // records changed meanwhile go to the card now, not at the minute
        if let Some(s) = shell.pim() {
            s.retry();
        }
        sd.set_read_only(ls.switches.no_writes());
        let id = sd.identity();
        rp_hal_x51v::cardsink::sd_back(id.rca, id.high_capacity, id.wide, id.blocks);
    } else if let Some(v) = visitor {
        let visit = VISIT.with(|n| {
            *n = rp_today::cardback::next_visit(last);
            *n
        });
        start = rp_today::cardback::place(visit, v.start);
        sd.set_read_only(ls.switches.locked());
    } else {
        sd.shut();
    }
    if said.is_ok() || visitor.is_some() {
        forget_sectors();
        let _ = find_places(&mut c, start);
        games::card_moved(0, true);
        files::card_moved(0);
        shell.cards_moved();
    }
    *card = Some((c, start));
    let _ = rp_logln!(
        RunLog,
        "SD slot: the card {}{} ({} files looked at) in {} us",
        match said {
            Ok(()) => "is the same, and goes on",
            Err(e) => e,
        },
        if visitor.is_some() { ": a visitor" } else { "" },
        n,
        rt::ticks().wrapping_sub(t0) / 13 * 4
    );
    match (said, failed) {
        (Ok(()), _) => "SD card back",
        (_, Some(_)) => "SD card didn't start",
        _ if visitor.is_some() => "SD card ready",
        _ => "Restart to use card",
    }
}

/// One look at them all: `held` the buttons down now, `media` the word a
/// headset's presses ask of the player. Whether the buttons go nowhere: hold
/// is on, or power and the centre are this pair's (the changes the pen's
/// thread kept meanwhile are then read and dropped).
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn switches_pass(
    sw: &mut Switches,
    now_ms: u64,
    held: rp_drv_pxa_keypad::Pressed,
    gpio: &rp_audio_x51v::SharedGpio,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &mut Option<rp_audio_x51v::BoardCpld>,
    shell: &mut Shell,
    media: &mut Option<&'static [u8]>,
    redraw: &mut bool,
) -> bool {
    let now = now_ms as u32;
    let listening = audio
        .as_ref()
        .is_some_and(|a| a.is_up() && a.listening().is_none());
    let (power, edge, hold, jack, cord, sd, dock) = {
        watch();
        let (power_edge, sd_edge) = (edge(POWER_GPIO), edge(SD_DETECT));
        let mut g = gpio.borrow_mut();
        if !sw.armed {
            sw.armed = true;
            // Windows Mobile hands over with the infrared part on (GPIO81
            // an output at 0 in every saved log) and nothing here uses it:
            // off, where Dell's driver leaves it until a beam. Only as the
            // plain output it was found to be.
            if shown::IR_OFF && g.is_output(IR_OFF_GPIO) && g.function(IR_OFF_GPIO) == 0 {
                let was = g.read(IR_OFF_GPIO);
                g.write(IR_OFF_GPIO, true);
                let _ = rp_logln!(
                    RunLog,
                    "infrared: off (GPIO81 {} -> {})",
                    u8::from(was),
                    u8::from(g.read(IR_OFF_GPIO))
                );
            }
        }
        (
            g.read(POWER_GPIO),
            power_edge,
            g.read(HOLD_GPIO),
            listening && g.read(rp_audio_x51v::JACK),
            g.read(CORD_GPIO),
            (g.read(SD_DETECT), g.read(SD_LOCK_GPIO), sd_edge),
            ATTACHED_GPIOS.map(|p| g.read(p)),
        )
    };
    if let Some(act) = sw.power.update(now, power, edge, shell.is_off()) {
        let _ = rp_logln!(RunLog, "power: the button: {act:?} at {now_ms} ms");
        match act {
            PowerAct::Off => shell.power_off(),
            PowerAct::Wake => shell.power_on(),
            PowerAct::Light => shell.toggle_light(),
        }
        *redraw = true;
    }
    let centre = held.contains(rp_drv_pxa_keypad::Button::Enter);
    if sw.pair.update(
        sw.power.is_down() && !shell.is_off(),
        centre && !sw.hold.on(),
    ) {
        // this press of power is spent: letting go doesn't turn it off
        sw.power.taken(now, true);
        let _ = rp_logln!(RunLog, "power and the centre: align screen at {now_ms} ms");
        shell.start_align();
        *redraw = true;
    }
    if let Some(on) = sw.hold.update(now, hold) {
        let _ = rp_logln!(
            RunLog,
            "hold: the switch {} at {now_ms} ms",
            if on { "on" } else { "off" }
        );
        sw.told = false;
    }
    if sw.hold.on() {
        // a button pressed under it: said once, never with the screen off
        if held != rp_drv_pxa_keypad::Pressed::NONE && !sw.told && !shell.on_standby() {
            sw.told = true;
            shell.tell("Hold is on");
            *redraw = true;
        }
    }
    if let Some(c) = super::radios::cpld_of(audio, spare_cpld)
        && let Some(open) = sw.latch.update(now, c.read(LATCH_REG))
    {
        let _ = rp_logln!(
            RunLog,
            "battery: the latch {} at {now_ms} ms",
            if open { "open" } else { "closed" }
        );
        if open {
            // the pack may be out in a second: what the card is owed now
            rp_hal_x51v::cardsink::flush();
            shell.tell("Battery latch open");
            *redraw = true;
        }
    }
    if let Some(on) = sw.dock.update(now, dock) {
        // the serial port joined to a cradle or a keyboard, and to nothing
        // else, as Dell's (docs/hw/serial.md "Which attachment is on")
        let port = on.wants_port();
        if shown::DOCK_PORT
            && let Some(c) = super::radios::cpld_of(audio, spare_cpld)
        {
            c.set_dock_port(port);
        }
        let _ = rp_logln!(
            RunLog,
            "dock connector: {on:?}, its port {} at {now_ms} ms",
            match (shown::DOCK_PORT, port) {
                (false, _) => "left alone",
                (true, true) => "on",
                (true, false) => "off",
            }
        );
    }
    if let Some(came) = sw.slot.update(now, sd.0, sd.2) {
        // A card that left has forgotten its address, and the one that
        // comes may be another: nothing is written to it until `sd_back`
        // has started it and knows it (R740).
        let _ = rp_logln!(
            RunLog,
            "SD slot: the card {} (lock tab {}) at {now_ms} ms",
            if came { "in" } else { "out" },
            u8::from(sd.1)
        );
        // The slot's power off with nothing in it, as Dell's (only once a
        // card was seen to leave: at the start a worn contact may say
        // "empty" of a card that works).
        if shown::SD_POWER
            && let Some(c) = super::radios::cpld_of(audio, spare_cpld)
        {
            c.set_sd_power(came);
        }
        if came {
            sw.sd_came = true;
        } else {
            games::card_moved(0, false);
            files::card_moved(0);
            shell.cards_moved();
            shell.tell("SD card out");
            *redraw = true;
        }
    }
    if let Some(on) = sw.slot.tab(now, sd.1) {
        let _ = rp_logln!(
            RunLog,
            "SD slot: the lock tab {} at {now_ms} ms",
            if on { "locked" } else { "open" }
        );
        if on {
            shell.tell("SD card locked");
            *redraw = true;
        }
    }
    let presses = sw.cord.update(now, jack, cord);
    let was = sw.heard;
    let keep = sw
        .heard
        .update(now, presses.is_some(), listening && !jack, shell.is_off());
    // (asked every pass: the quiet time starts over, and a chip put to
    // sleep with the light comes back)
    if keep
        && let Some(a) = audio.as_mut()
        && a.listening().is_none()
    {
        // (coming back a step a pass: the pass never waits for the chip)
        if a.is_up() {
            let _ = a.wake();
        } else {
            let _ = a.up_step();
        }
    }
    if was.on() && !keep {
        let _ = rp_logln!(RunLog, "headset: its button let go at {now_ms} ms");
    }
    if let Some(n) = presses {
        let _ = rp_logln!(RunLog, "headset: its button, {n} at {now_ms} ms");
        *media = Some(match n {
            1 => b"pause",
            2 => b"next",
            _ => b"back",
        });
    }
    sw.hold.on() || sw.pair.holds()
}
