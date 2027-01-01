//! The drivers' group test (R1330, docs/drivers/test-cards.md): what the test
//! program can't see of its own system, timed from the hardware's own lines.
//! A test build's alone (`RP_TODAY_DRIVERS=1`): sound held at the test level,
//! no standby. While Bluetooth's current is measured the battery is read
//! every 2 s and the card is left alone: a line written to it holds the core's
//! voltage up for 2 s (the battery session, 2026-12-26), so a test that logged
//! as it went would measure its own log.
//!
//! Rule 0. `rp-wmgroup` times the same three things under Windows Mobile from
//! outside, by looking once a millisecond; here the loop looks once a pass,
//! so a time can only come out late, never early.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_pxa_keypad::Button;
use rp_today::cardproof::Own;

pub(crate) const ON: bool = option_env!("RP_TODAY_DRIVERS").is_some();
/// 0: the dock's power is in (docs/hw/battery.md).
const POWER_IN: u8 = 11;

struct Seen {
    /// The dock's line, and when it moved until the system says so.
    dock: Option<bool>,
    moved: Option<u32>,
    /// The Wireless button down; its press, a radio on then.
    wireless: bool,
    pressed: Option<u32>,
    /// When it was last down, ms.
    last: u64,
    /// The hold switch, the centre button, its presses under it.
    hold: bool,
    enter: bool,
    under: u32,
}

/// Bluetooth's current: settled, then read, after each switch of its supply
/// on the battery.
const SETTLE_MS: u64 = 15_000;
const READ_MS: u64 = 50_000;
const EVERY_MS: u64 = 2_000;
/// A radio takes up to a second to follow the button.
const BY_HAND_MS: u64 = 10_000;

struct Current {
    /// Bluetooth's supply and whether Wi-Fi is joined, and when either last
    /// changed (0: read already, or no change since the start).
    on: Option<(bool, bool)>,
    since: u64,
    sum: u32,
    n: u32,
    least: u32,
    most: u32,
}

static CURRENT: rt::Global<Current> = rt::Global::new(Current {
    on: None,
    since: 0,
    sum: 0,
    n: 0,
    least: u32::MAX,
    most: 0,
});

/// The next battery reading in `next` ms, or sooner while one is measured.
pub(super) fn every(next: u64) -> u64 {
    if ON && CURRENT.with(|c| c.since != 0) {
        next.min(EVERY_MS)
    } else {
        next
    }
}

/// The radios as they are now, at `now` ms; `by_hand`: the Wireless
/// button may have switched it, which measures nothing.
fn supply(on: (bool, bool), by_hand: bool, now: u64) {
    let began = CURRENT.with(|c| {
        let began = c.on.replace(on).is_some_and(|was| was != on) && !by_hand;
        if began {
            (c.since, c.sum, c.n, c.least, c.most) = (now.max(1), 0, 0, u32::MAX, 0);
        }
        began
    });
    if began {
        rp_hal_x51v::cardsink::hold(false);
        rp_hal_x51v::cardsink::flush();
        rp_hal_x51v::cardsink::hold(true);
    }
}

/// A battery reading: one line once enough are in, none before.
pub(super) fn reading(ma: u32, docked: bool, now: u64) {
    if !ON {
        return;
    }
    let said = CURRENT.with(|c| {
        if c.since == 0 {
            return None;
        }
        let gone = now.saturating_sub(c.since);
        if gone >= SETTLE_MS && !docked {
            c.sum += ma;
            c.n += 1;
            (c.least, c.most) = (c.least.min(ma), c.most.max(ma));
        }
        (docked || gone >= SETTLE_MS + READ_MS).then(|| {
            c.since = 0;
            (c.on, c.sum, c.n, c.least, c.most)
        })
    });
    let Some((on, sum, n, least, most)) = said else {
        return;
    };
    rp_hal_x51v::cardsink::hold(false);
    let on = match on {
        Some((true, false)) => "bluetooth on",
        Some((false, true)) => "wi-fi joined and idle",
        Some((true, true)) => "bluetooth on, wi-fi joined",
        _ => "bluetooth and wi-fi off",
    };
    let _ = if docked || n == 0 {
        rp_logln!(RunLog, "group: {on}: no figure, on the dock's power")
    } else {
        rp_logln!(
            RunLog,
            "group: {on}: {} mA over {n} readings ({least} to {most})",
            sum / n
        )
    };
}

fn ms(from: u32) -> u32 {
    rt::ticks().wrapping_sub(from) / TICKS_MS
}

/// An ask answered later, by whoever it was handed to.
pub(super) const LATER: &str = "later";

/// The battery's run (R659, [`draws`]): asked for, then under way.
static DRAWS: rt::Global<Option<bool>> = rt::Global::new(None);

/// Begins the battery's run once asked, and tells the test program when it
/// is over: whether it is under way. Never with the lower core voltage: that
/// needs approval, by name, and a build that says so.
fn battery(shell: &mut Shell, now_ms: u64) -> bool {
    match DRAWS.with(|d| *d) {
        None => false,
        Some(false) => {
            DRAWS.with(|d| *d = Some(true));
            draws::start(rp_today::draws::Allowed::default(), now_ms);
            true
        }
        Some(true) if draws::over() => {
            DRAWS.with(|d| *d = None);
            shell.card_answer(true, b"k");
            false
        }
        Some(true) => true,
    }
}

#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn pass(
    gpio: &rp_audio_x51v::SharedGpio,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &mut Option<rp_audio_x51v::BoardCpld>,
    shell: &mut Shell,
    now_ms: u64,
) {
    static SEEN: rt::Global<Seen> = rt::Global::new(Seen {
        dock: None,
        moved: None,
        wireless: false,
        pressed: None,
        last: 0,
        hold: false,
        enter: false,
        under: 0,
    });
    // (the battery's run sets it itself, a pass at a time)
    if !battery(shell, now_ms) {
        shell.allow_standby(false);
    }
    let (dock, hold) = {
        let mut g = gpio.borrow_mut();
        // (both lines are low when they say yes: docs/hw/keypad.md)
        (!g.read(POWER_IN), !g.read(rp_drv_switches::HOLD_GPIO))
    };
    let held = pen::keys_now().0;
    let (enter, wireless) = (held.contains(Button::Enter), held.contains(Button::Wifi));
    // (each radio's own supply, as `power::on_log` reads it)
    if WANT.with(|w| core::mem::replace(w, *w & !4)) & 4 != 0
        && let Some(c) = radios::cpld_of(audio, spare_cpld)
    {
        chip(c);
    }
    let (wifi, bt) = radios::cpld_of(audio, spare_cpld).map_or((false, false), |c| {
        (c.shadow(0x1C) & 1 != 0, c.shadow(0x16) & 8 != 0)
    });
    let on = wifi || bt;
    let last = SEEN.with(|s| {
        if wireless {
            s.last = now_ms;
        }
        s.last
    });
    supply(
        (bt, AIR.with(|a| a.up)),
        last != 0 && now_ms - last < BY_HAND_MS,
        now_ms,
    );
    let says = shell.battery().map(|b| b.docked);
    SEEN.with(|s| {
        if s.dock.replace(dock).is_some_and(|was| was != dock) {
            s.moved = Some(rt::ticks());
        }
        if says == Some(dock)
            && let Some(t) = s.moved.take()
        {
            let _ = rp_logln!(
                RunLog,
                "group: dock {}: {} ms from its line to the system's notice",
                if dock { "in" } else { "out" },
                ms(t)
            );
        }
        if wireless && !core::mem::replace(&mut s.wireless, wireless) {
            s.pressed = on.then(rt::ticks);
            let _ = rp_logln!(RunLog, "group: wireless pressed, a radio on: {on}");
        }
        s.wireless = wireless;
        if !on && let Some(t) = s.pressed.take() {
            let _ = rp_logln!(
                RunLog,
                "group: both radios without power {} ms after the press",
                ms(t)
            );
        }
        if hold && enter && !s.enter {
            s.under += 1;
        }
        s.enter = enter;
        if core::mem::replace(&mut s.hold, hold) && !hold {
            let _ = rp_logln!(
                RunLog,
                "group: hold off: the centre was pressed {} times under it",
                core::mem::take(&mut s.under)
            );
        }
    });
}

/// The test's own files, never one of the user's: made, read and removed here.
const FILES: [&str; 2] = ["rp-group-a.tmp", "rp-group-b.tmp"];
/// The file the raw writes go inside.
const OWN: &str = "rp-group-r.tmp";
const FILE: usize = 4 << 20;
const PIECE: usize = 64 * 1024;

fn kib_s(bytes: usize, ticks: u32) -> u64 {
    bytes as u64 * u64::from(rt::TICK_HZ) / (u64::from(ticks.max(1)) * 1024)
}

/// An engine that isn't there: it stands where [`mixer`] puts it and plays
/// nothing. What the mixer hands it is written back from the cache as for
/// the real one, so that cost is in the figure.
struct NoEngine(usize);

impl rp_hal_api::DmaRing for NoEngine {
    fn start(&mut self, _: rp_hal_api::Port, _: &[u8]) -> bool {
        self.0 = 0;
        true
    }
    fn position(&mut self) -> Option<usize> {
        Some(self.0)
    }
    fn filled(&mut self, part: &[u8]) {
        rp_hal_pxa27x::cpu::clean_range(part.as_ptr() as u32, part.len() as u32);
    }
    fn stop(&mut self) {}
    fn piece(&self) -> usize {
        rp_audio::mixer::DMA_RING_BYTES / 32
    }
    fn stopped(&mut self) -> bool {
        false
    }
    fn end_at(&mut self, _: usize) -> rp_hal_api::RingEnd {
        rp_hal_api::RingEnd::Running
    }
}

/// Wakes timed, the frames each mixes (197 ms: a song's own wake is 200)
/// and the frames written at a time.
const WAKES: u32 = 30;
const WAKE_FRAMES: usize = 34 * PEN_FRAMES;
const PEN_FRAMES: usize = 256;

/// The loop's end of the switches ([`threads`]).
static BACK: rt::Global<Option<rp_kernel_os::ShellEvent>> = rt::Global::new(None);

/// The other thread woken: the loop's turn.
pub(super) fn answered() {
    if let Some(e) = BACK.with(|b| *b) {
        e.set();
    }
}

/// `thread_switch` and `sleep_lateness_max`, as `rp-wmbench` took Dell's:
/// two threads and two events, two switches a round; then 20 sleeps of
/// 10 ms, how late the worst woke. The loop's own thread and one of the
/// OS's, by the calls every one of its threads sleeps by.
#[inline(never)]
fn threads() -> Result<(), &'static str> {
    const TURNS: u32 = 5_000;
    const SLEEP: u32 = rt::TICK_HZ / 100;
    let other = splash::rested().ok_or("no other thread")?;
    let back = BACK
        .with(|b| {
            if b.is_none() {
                *b = rp_kernel_os::ShellEvent::new();
            }
            *b
        })
        .ok_or("no event left")?;
    let t = rt::ticks();
    for _ in 0..TURNS {
        other.set();
        if !back.wait(Some(rt::ticks().wrapping_add(rt::TICK_HZ / 10))) {
            return Err("the other thread never answered");
        }
    }
    let took = u64::from(rt::ticks().wrapping_sub(t));
    rt::check_in();
    let mut worst = 0;
    for _ in 0..20 {
        let t = rt::ticks();
        let _ = back.wait(Some(t.wrapping_add(SLEEP)));
        worst = worst.max(rt::ticks().wrapping_sub(t).saturating_sub(SLEEP));
    }
    rt::check_in();
    let _ = rp_logln!(
        RunLog,
        "group: thread switch {} ns over {} switches; sleeps of 10 ms late {} us at worst of 20",
        took * 1_000_000_000 / u64::from(rt::TICK_HZ) / u64::from(2 * TURNS),
        2 * TURNS,
        u64::from(worst) * 1_000_000 / u64::from(rt::TICK_HZ)
    );
    Ok(())
}

/// What our mixer takes for one 44.1 kHz stereo stream to the speaker, as
/// Dell's was asked (`sound_cpu`, `rp-wmdrivers`): the time of its wakes
/// over the time the sound lasts. No sound, no hardware. `split`: by stage
/// as well, whose own clock reads make the whole a little dearer, so the
/// figure is a run's without. His counts the interrupts and the thread
/// switches too; these are not in ours.
#[inline(never)]
fn mixer(room: &mut [u8], split: bool) -> Result<(), &'static str> {
    use rp_audio::mixer::{DMA_RING_BYTES, MIXER_BYTES, Mixer, StreamConfig, min_ring_bytes};
    let cfg = StreamConfig::new(rp_audio::role::Role::Media, 44_100, 2, WAKE_FRAMES as u32);
    let need = min_ring_bytes(&cfg).map_err(|_| "its stream refused")?;
    let (mem, rest) = room
        .split_at_mut_checked(MIXER_BYTES)
        .ok_or("no room for the mixer")?;
    // (three wakes' sound kept in it, so the mix never meets its end)
    let need = need.max(4 * WAKE_FRAMES * 4);
    let ring = rest.get_mut(..need).ok_or("no room for its stream")?;
    let mut engine = NoEngine(0);
    let mut m = Mixer::new(mem, true);
    if split {
        m.set_clock(rt::ticks);
    }
    let id = m.open(cfg, ring, 0).map_err(|_| "its stream not opened")?;
    // Loud and never the same twice: nothing in the chain is passed over.
    let mut noise = 0x2545_F491u32;
    let mut pen = [0i16; 2 * PEN_FRAMES];
    let (mut waking, mut writing) = (0u32, 0u32);
    let mut frames = 0u32;
    for k in 0..WAKES + 3 {
        let now = 197 * k;
        let t = rt::ticks();
        if k == 3 {
            // (the first mixes a whole ring ahead: not a song's own wake)
            m.start(&mut engine, now).map_err(|_| "it didn't start")?;
            writing = 0;
        } else if k > 3 {
            engine.0 = (engine.0 + 4 * WAKE_FRAMES) % DMA_RING_BYTES;
            m.tick(&mut engine, now);
            waking = waking.wrapping_add(rt::ticks().wrapping_sub(t));
            frames += WAKE_FRAMES as u32;
        }
        for _ in 0..WAKE_FRAMES / PEN_FRAMES {
            for s in &mut pen {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                *s = (noise as i16) / 2;
            }
            let t = rt::ticks();
            m.write(id, &pen, now).map_err(|_| "a write refused")?;
            writing = writing.wrapping_add(rt::ticks().wrapping_sub(t));
        }
        rt::check_in();
    }
    let s = m.stats();
    // hundredths of a percent; cycles as at 624 MHz, 192 a tick
    let share = |t: u32| {
        u64::from(t) * 44_100 * 10_000 / (u64::from(frames.max(1)) * u64::from(rt::TICK_HZ))
    };
    let cycles = |t: u64| t * 192 / u64::from(frames.max(1));
    let all = share(waking);
    let _ = rp_logln!(
        RunLog,
        "group: mixer {}.{:02} % of the processor, {} cycles a frame; {} more writing the sound in; {} late, {} dry, {} mixed again",
        all / 100,
        all % 100,
        cycles(u64::from(waking)),
        cycles(u64::from(writing)),
        s.late,
        s.starved,
        s.rewritten
    );
    if split {
        let _ = rp_logln!(
            RunLog,
            "group: mixer by stage, cycles a frame: {} the stream, {} the chain, {} written back; {} the clock and clearing, {} the ring's end",
            cycles(s.cyc_add),
            cycles(s.cyc_chain),
            cycles(s.cyc_filled),
            cycles(s.cyc_clock),
            cycles(s.cyc_end)
        );
    }
    Ok(())
}

/// What the test program asks to be timed (the round, so that no answer kept
/// from the one before is given). `None`: not such a question.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn bench(
    words: &[u8],
    sd: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
    room: &mut [u8],
) -> Option<Result<usize, &'static str>> {
    if !ON {
        return None;
    }
    let what = words.strip_prefix(b"bench ")?;
    // (the mixer's own run: its rounds and the SD card's, the rest's code
    // left out, or Game Mode's room is gone)
    if ONLY && !matches!(what.get(..2)?, b"mi" | b"sd") && !(CF_ONLY && what.starts_with(b"rd")) {
        return None;
    }
    let (name, card) = match what.get(..2)? {
        b"sd" => ("SD", sd),
        // (the write order, on the SD card: `order`)
        b"or" => ("SD order", sd),
        // (R1344's failing round over again: the slow way, then by DMA)
        b"ov" => ("SD over", sd),
        // (the ordinary files, on the SD card)
        b"fi" => ("SD files", sd),
        // (a build that may change nothing on the CF card: its round is left
        // out, and stops none of the SD card's)
        b"cf" if rp_drv_cf::READ_ONLY => {
            let _ = rp_logln!(
                RunLog,
                "group: files CF: read only in this build, none written"
            );
            return Some(Err("the CF card is read only here"));
        }
        b"cf" => {
            if cf.is_none() {
                *cf = take_cf_card();
            }
            ("CF", cf)
        }
        // (the CF card's ways of reading, nothing written)
        b"rd" => {
            if cf.is_none() {
                *cf = take_cf_card();
            }
            let r = match cf.as_mut() {
                Some((card, start)) => cf_reads(card, *start, room),
                None => Err("no card"),
            };
            if let Err(e) = r {
                let _ = rp_logln!(RunLog, "group: CF reading: {e}");
            }
            *room.first_mut()? = b'k';
            return Some(r.map(|()| 1));
        }
        // (the engines are the loop's: [`engines`], its next pass)
        // (the whole OS's battery run, `draws`: out of the dock)
        b"dr" if draws::ON => {
            DRAWS.with(|d| *d = Some(false));
            return Some(Err(LATER));
        }
        b"dr" => {
            let _ = rp_logln!(RunLog, "group: no battery run in this build");
            return Some(Ok(0));
        }
        // (Wi-Fi's part runs by itself: [`air`]; asked again until over)
        b"wi" => {
            return Some(AIR.with(|a| {
                if what.starts_with(b"wifi go") {
                    a.step = AirStep::Off;
                    a.n = 0;
                    a.at = 0;
                }
                if a.step == AirStep::Over {
                    Ok(1)
                } else {
                    Err("not over yet")
                }
            }));
        }
        b"mi" => {
            if !MIXER {
                let _ = rp_logln!(RunLog, "group: mixer left out of this build");
                return Some(Ok(1));
            }
            if ONLY {
                super::codefetch::time(room);
            }
            let split = what.last().is_some_and(|b| b & 1 == 0);
            let r = mixer(room, split);
            if let Err(e) = r {
                let _ = rp_logln!(RunLog, "group: mixer not timed: {e}");
            }
            *room.first_mut()? = b'k';
            return Some(r.map(|()| 1));
        }
        b"th" => {
            let r = threads();
            if let Err(e) = r {
                let _ = rp_logln!(RunLog, "group: threads not timed: {e}");
            }
            *room.first_mut()? = b'k';
            return Some(r.map(|()| 1));
        }
        k @ (b"2d" | b"3d" | b"ch" | b"sc" | b"bu") => {
            let bit = match k {
                b"2d" => 1,
                b"3d" => 2,
                b"ch" => 4,
                b"bu" => 16,
                _ => 8,
            };
            WANT.with(|w| *w |= bit);
            *room.first_mut()? = b'k';
            return Some(Ok(1));
        }
        _ => return None,
    };
    let Some((card, start)) = card.as_mut() else {
        let _ = rp_logln!(RunLog, "group: files {name}: no card");
        return Some(Err("no card"));
    };
    let start = *start;
    rp_hal_x51v::cardsink::settle();
    // (a digit, or [`WAYS`]'s letters, more than fifteen)
    let bits = if what.starts_with(b"ov") { 0x1F } else { 0x0F };
    let round = what.last().map_or(0, |b| u32::from(b & bits));
    if STOPPED.with(|s| *s) {
        let _ = rp_logln!(RunLog, "group: {name}: writes were stopped, none made");
        return Some(Err("writes were stopped"));
    }
    // (a buffer off a cache line goes by the FIFO: the log says which way
    // these went)
    let off = room.as_ptr().align_offset(32);
    let from = if room.len() >= 2 * PIECE + off {
        off
    } else {
        0
    };
    let by_dma = card.dma_runs();
    let before = card.write_runs();
    // R1344: the round that loses, by the FIFO as the OS writes, one thing
    // changed at a time.
    let over = !ONLY && what.starts_with(b"over");
    let way = if over {
        WAYS.get((round as usize).wrapping_sub(1)).copied()
    } else {
        None
    };
    if over {
        let warm = WARMTH.with(|w| *w);
        let _ = rp_logln!(
            RunLog,
            "group: {name} round {round}, {way:?}: {warm:?} tenths of a degree, ends at {TOO_WARM}, its words' mark {:#010x}",
            run_mark()
        );
        let id = if round == 1 { card.cid() } else { Some([0; 4]) };
        if round == 1 {
            // (maker, name, revision and date; never its serial number)
            if let Some(w) = id {
                let mut b = [0u8; 8];
                b[..4].copy_from_slice(&w[0].to_be_bytes());
                b[4..].copy_from_slice(&w[1].to_be_bytes());
                for c in &mut b[1..] {
                    if !c.is_ascii_graphic() {
                        *c = b'?';
                    }
                }
                let _ = rp_logln!(
                    RunLog,
                    "group: {name} the card: maker {:#04x}, {}, {}, revision {}.{}, made {}-{:02}",
                    b[0],
                    core::str::from_utf8(&b[1..3]).unwrap_or("?"),
                    core::str::from_utf8(&b[3..]).unwrap_or("?"),
                    w[2] >> 28,
                    w[2] >> 24 & 0xF,
                    2000 + (w[3] >> 12 & 0xFF),
                    w[3] >> 8 & 0xF
                );
            }
        }
        if way.is_none() || id.is_none() || warm.is_some_and(|t| t >= TOO_WARM) {
            STOPPED.with(|s| *s = true);
            let _ = rp_logln!(
                RunLog,
                "group: {name}: too warm, or the card gave no number: stopped"
            );
            return Some(Err("not begun"));
        }
    }
    // Never again by DMA once a run fell back.
    let on = (!over || way == Some(Way::Dma)) && before.is_some_and(|b| b.fell_back == 0);
    let on = card.writes_by_dma(on);
    if let Some(way) = way {
        card.runs_of(way.most());
    }
    let done = if !ONLY && what.starts_with(b"fi") {
        everyday(card, start, &mut room[from..])
    } else if !ONLY && what.starts_with(b"or") {
        order(name, card, start, &mut room[from..])
    } else {
        // (the replay's rounds are odd, as the one that failed, and no two
        // hold the same words)
        let n = if over { round * 2 - 1 } else { round };
        files(name, card, start, &mut room[from..], n, on, way)
    };
    card.runs_of(rp_drv_sdcard::ANY_RUN);
    // The OS's own writes stay as they were until the proof is read.
    card.writes_by_dma(false);
    if let (Some(a), Some(b)) = (by_dma, card.dma_runs()) {
        let _ = rp_logln!(
            RunLog,
            "group: {name} transfers by DMA: {}, the buffer {} bytes off a line",
            b.wrapping_sub(a),
            room[from..].as_ptr().align_offset(32)
        );
    }
    if let (Some(a), Some(b)) = (before, card.write_runs()) {
        let _ = rp_logln!(
            RunLog,
            "group: {name} write runs: {} by DMA ({}), {} by the FIFO, fell back {} times; the card refused {} by the CRC, {} at the stop",
            b.dma.wrapping_sub(a.dma),
            if on { "allowed" } else { "not allowed" },
            b.fifo.wrapping_sub(a.fifo),
            b.fell_back,
            b.refused,
            card.told_at_stop()
        );
    }
    if let Err(e) = done {
        let _ = rp_logln!(RunLog, "group: files {name}: {e}");
    } else if over {
        let (n, kib) = STRAIGHT.with(|s| *s);
        let _ = rp_logln!(
            RunLog,
            "group: {name} round {round} over, {:?}: straight to the card so far {n} commands, {kib} KiB",
            way.unwrap_or(Way::Same)
        );
        if round as usize == WAYS.len() {
            // What the rounds are worth: said here, so nobody has to.
            let lost = LOST.with(|l| *l);
            let took = TOOK.with(|t| *t);
            for ((way, lost), t) in WAYS.iter().zip(lost).zip(took) {
                // (3,840 KiB a pass)
                let passes = if way.many() { LENGTHS.len() } else { 1 };
                let kib = (passes * 3840) as u64 * u64::from(rt::TICK_HZ);
                let _ = rp_logln!(
                    RunLog,
                    "group: {name} all rounds: {way:?} over {}, lost {lost:?}, {} KB/s, its remedy's time in it",
                    if way.many() && !way.long_ground() {
                        "its own ground"
                    } else {
                        "ground of 192 KiB commands"
                    },
                    kib / t.max(1)
                );
            }
            let all = WAYS.iter().zip(lost);
            let bad = all.filter(|(w, l)| **w == Way::Same && l.is_some_and(|l| l > 0));
            for of in [
                Way::Real,
                Way::One,
                Way::Dma,
                Way::Capped,
                Way::Erased,
                Way::Reselected,
                Way::Tried,
            ] {
                let good = WAYS.iter().zip(lost);
                let good = good.filter(|(w, l)| **w == of && *l == Some(0));
                let _ = rp_logln!(
                    RunLog,
                    "group: {name} the OS's own lengths, {of:?}: lost nothing in {} of 3",
                    good.count()
                );
            }
            let _ = rp_logln!(
                RunLog,
                "group: {name} the old way lost in {} of 3: {}",
                bad.clone().count(),
                if bad.count() == 3 {
                    "a round that lost nothing means something"
                } else {
                    "A ROUND THAT LOST NOTHING PROVES LITTLE"
                }
            );
        }
    }
    *room.first_mut()? = b'k';
    Some(done.map(|()| 1))
}

/// A card's erase block in sectors (ADR-0036 decision 6).
const ERASE: u32 = 8192;

/// A byte came back wrong: nothing more is written by this test, on either
/// card, and its files are left as they are to be looked at.
static STOPPED: rt::Global<bool> = rt::Global::new(false);
const WRONG: &str = "IT READ BACK WRONG: writes stopped";

/// Which run this is, so what the run before left is never taken for it.
static RUN_MARK: rt::Global<u32> = rt::Global::new(0);
fn run_mark() -> u32 {
    RUN_MARK.with(|m| {
        if *m == 0 {
            *m = rt::ticks() | 1;
        }
        *m
    })
}

/// [`FILE`] bytes of area `area` ([`rp_today::cardproof`]) written from
/// sector 0 on by `write`: the slowest piece's ticks. The filling is in the
/// caller's time, a hundredth or so: a figure can only come out low by it.
fn pieces(
    area: u32,
    piece: &mut [u8],
    write: &mut dyn FnMut(u32, &[u8]) -> Result<(), &'static str>,
) -> Result<u32, &'static str> {
    let mut worst = 0;
    for i in 0..FILE / PIECE {
        rt::check_in();
        rp_today::cardproof::fill(piece, run_mark(), area, (i * PIECE) as u32);
        let t0 = rt::ticks();
        write((i * PIECE / BLOCK) as u32, piece)?;
        worst = worst.max(rt::ticks().wrapping_sub(t0));
    }
    Ok(worst)
}

/// What reading an area back found, on the log; wrong: [`STOPPED`].
fn judge(
    name: &str,
    what: &str,
    found: rp_today::cardproof::Found,
    bytes: usize,
) -> Result<(), &'static str> {
    let _ = rp_logln!(
        RunLog,
        "group: {name} {what} compared: {} bytes, {} differ, the first at {}",
        found.read,
        found.wrong,
        found.first
    );
    if found.whole(bytes as u32) {
        return Ok(());
    }
    STOPPED.with(|s| *s = true);
    let _ = rp_logln!(RunLog, "group: {name} {what}: {WRONG}");
    Err(WRONG)
}

/// The area at sector `lba` read from the card, not from the sectors the OS
/// keeps, and every byte compared.
fn compare(
    name: &str,
    what: &str,
    card: &mut Card,
    lba: u32,
    area: u32,
    work: &mut [u8],
) -> Result<(), &'static str> {
    forget_sectors();
    let mut found = rp_today::cardproof::Found::default();
    for i in 0..FILE / PIECE {
        rt::check_in();
        rp_hal_api::BlockDevice::read_blocks(&mut *card, lba + (i * PIECE / BLOCK) as u32, work)
            .map_err(|_| "the card could not be read back")?;
        found.look(work, run_mark(), area);
    }
    judge(name, what, found, FILE)
}

/// The test's own file ([`OWN`]) made by the file system, by the OS's own
/// way of writing, and where it lies: all a raw write of the test's may
/// touch. `on`: the writes by DMA the test is for, on again after it.
fn own_file(
    name: &str,
    card: &mut Card,
    start: u32,
    work: &mut [u8],
    on: bool,
) -> Result<Own, &'static str> {
    card.writes_by_dma(false);
    let was = card.write_runs();
    let own = rp_today::cardproof::own(&mut *card, start, OWN, 3 * FILE, work);
    let fifo = match (was, card.write_runs()) {
        (Some(a), Some(b)) => b.fifo.wrapping_sub(a.fifo),
        _ => 0,
    };
    card.writes_by_dma(on);
    let own = own?;
    let _ = rp_logln!(
        RunLog,
        "group: {name} its own file made: {fifo} write runs, all by the FIFO"
    );
    for (first, n) in own.runs() {
        let _ = rp_logln!(
            RunLog,
            "group: {name} its own file: {n} sectors from {first}"
        );
    }
    Ok(own)
}

/// The ways [`lengths`] sends its passes in R1344's rounds: one thing
/// changed in each, the round that loses otherwise the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// As the OS wrote up to kit 22.1: commands as long as the caller's.
    Same,
    /// The same with one command left out on purpose: the test must see it.
    LeftOut,
    /// The lengths the OS writes ([`LENGTHS`]), no ceiling.
    Real,
    /// The same, no command over 64 KiB, the ground under them neither: the
    /// first choice, as it costs nothing.
    One,
    /// The same as [`Way::One`] by DMA, our fastest way, off in the OS since
    /// the fault was found: DMA did not cause it.
    Dma,
    /// The same under a ceiling of 32 KiB ([`rp_drv_sdcard::LONGEST_RUN`]),
    /// over the old way's ground.
    Capped,
    /// As [`Way::One`] but over the old way's ground, laid anew before each
    /// pass (a PC or a camera leaves such ground too), the place then erased.
    Erased,
    /// The same ground, the card let go and taken again before each pass.
    Reselected,
    /// The old way, 4 MB written elsewhere between its two passes: whether
    /// ground laid long ago loses as ground just laid does.
    Aged,
    /// The same ground, each write read back at once and sent again until
    /// right.
    Tried,
}
/// The rounds. The old way first, in the middle and last: a round that
/// loses nothing says something only between two that do.
const WAYS: [Way; 26] = [
    Way::Same,
    Way::LeftOut,
    Way::One,
    Way::Real,
    Way::Dma,
    Way::Capped,
    Way::Aged,
    Way::Erased,
    Way::One,
    Way::Dma,
    Way::Reselected,
    Way::Tried,
    Way::Same,
    Way::Real,
    Way::Capped,
    Way::One,
    Way::Erased,
    Way::Dma,
    Way::Reselected,
    Way::Tried,
    Way::Capped,
    Way::Real,
    Way::Erased,
    Way::Reselected,
    Way::Tried,
    Way::Same,
];
impl Way {
    /// Whether it writes the OS's own lengths, a pass each.
    const fn many(self) -> bool {
        !matches!(self, Self::Same | Self::LeftOut | Self::Aged)
    }
    /// Whether its passes each go over ground of 192 KiB commands.
    const fn long_ground(self) -> bool {
        matches!(
            self,
            Self::Capped | Self::Erased | Self::Reselected | Self::Tried
        )
    }
    /// The most blocks a command of it may have.
    const fn most(self) -> u32 {
        match self {
            Self::One | Self::Dma | Self::Erased | Self::Reselected | Self::Tried => {
                (PIECE / BLOCK) as u32
            }
            Self::Capped => rp_drv_sdcard::LONGEST_RUN,
            _ => rp_drv_sdcard::ANY_RUN,
        }
    }
}
/// What a round of the OS's lengths ([`Way::many`]) writes over its ground, a
/// pass each: the blocks of the writes that make up every 64 KiB. The order
/// turns with the round, so each comes after each. (The OS's writers:
/// settings, folders and the log 1, covers 8 and any length up to 123,
/// faces and pictures 32, recordings and maps 64, the PC's files 128, an
/// app's save up to 504 and then its rest: [`SAVE`].)
const LENGTHS: [&[usize]; 7] = [
    &SAVE,
    &[128],
    &[64, 64],
    &[1, 1, 1, 1, 1, 1, 1, 1, 32, 23, 57, 8],
    &[123, 5],
    &[32, 32, 32, 32],
    &[8, 16, 64, 7, 1, 32],
];
/// An app's save (`cardfiles::put_from`, 252 KiB a piece) of 352 KiB, and a
/// small one after it: 384 KiB in all, ten of them a pass.
const SAVE: [usize; 5] = [504, 128, 64, 8, 64];
/// The most times [`Way::Tried`] sends a command again.
const TRIES: u32 = 10;
/// The commands lost of each round's first passes, for the last line; a
/// round not run has none.
static LOST: rt::Global<[Option<u32>; WAYS.len()]> = rt::Global::new([None; WAYS.len()]);
/// The ticks each round's passes over their ground took, the remedy's too.
static TOOK: rt::Global<[u64; WAYS.len()]> = rt::Global::new([0; WAYS.len()]);
/// What [`to_card`] has sent this run: commands, KiB.
static STRAIGHT: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

/// Straight to the card, inside the test's own file only: anything else is
/// refused and nothing more is written.
fn to_card(card: &mut Card, own: &Own, lba: u32, data: &[u8]) -> Result<(), &'static str> {
    if !own.holds(lba, data.len().div_ceil(BLOCK)) {
        STOPPED.with(|s| *s = true);
        let _ = rp_logln!(
            RunLog,
            "group: A WRITE OUTSIDE THE TEST'S OWN FILE REFUSED, at sector {lba}: writes stopped"
        );
        return Err("a write outside its own file");
    }
    STRAIGHT.with(|s| {
        s.0 += 1;
        s.1 += (data.len() / 1024) as u32;
    });
    rp_hal_api::BlockDevice::write_blocks(card, lba, data).map_err(|_| "the card refused a write")
}

/// The same 4 MB on an erase block and half a block off one, back to back,
/// inside the test's own file: whether the place alone sets the speed. The two
/// swap turns each round, so neither gains by going second.
fn placed(
    name: &str,
    card: &mut Card,
    own: &Own,
    piece: &mut [u8],
    work: &mut [u8],
    round: u32,
) -> Result<(), &'static str> {
    // (half a block off one ends inside the second)
    let Some(lba) = own.whole(ERASE, 2) else {
        let _ = rp_logln!(
            RunLog,
            "group: {name} place: no two erase blocks in its own file, no figure"
        );
        return Ok(());
    };
    let mut turns = [("on an erase block", 0), ("half a block off", ERASE / 2)];
    if !round.is_multiple_of(2) {
        turns.reverse();
    }
    for (k, (what, from)) in turns.into_iter().enumerate() {
        let area = round * 8 + 4 + k as u32;
        let t0 = rt::ticks();
        let worst = pieces(area, piece, &mut |at, p| {
            to_card(card, own, lba + from + at, p)
        })?;
        let speed = kib_s(FILE, rt::ticks().wrapping_sub(t0));
        let _ = rp_logln!(
            RunLog,
            "group: {name} place, {what}: {speed} KB/s, the slowest piece {} us",
            worst / 13 * 4
        );
        compare(name, what, card, lba + from, area, work)?;
    }
    Ok(())
}

/// The same 3,840 KiB in commands of 64 KiB and of 192, twice each and the
/// turns swapped, in the test's own file (R1340): whether the length of a
/// command sets the speed. Every byte compared as before.
///
/// The second pass of an odd round lost its commands 49 and 52 on the X51v,
/// by DMA and by the FIFO (R1344). `way`: that round, its two first passes
/// only, one thing changed; a piece that is wrong is then named, with whose
/// words it holds, sent once more and read again, and the rounds go on: it
/// all lies in the test's own file. With none, any wrong byte ends the test.
fn lengths(
    name: &str,
    card: &mut Card,
    own: &Own,
    room: &mut [u8],
    round: u32,
    way: Option<Way>,
) -> Result<(), &'static str> {
    use rp_today::cardproof::{Found, fill};
    const LONG: usize = 3 * PIECE;
    const ALL: usize = 20 * LONG;
    const SAVED: usize = 2 * LONG;
    const { assert!(ALL / PIECE <= 64 && ALL.is_multiple_of(SAVED)) };
    let (Some(lba), Some(room)) = (own.whole(ERASE, 1), room.get_mut(..SAVE[0] * BLOCK)) else {
        let _ = rp_logln!(RunLog, "group: {name} commands: no room, no figure");
        return if way.is_some() {
            Err("no room")
        } else {
            Ok(())
        };
    };
    let read = |card: &mut Card, at: usize, to: &mut [u8]| {
        forget_sectors();
        rp_hal_api::BlockDevice::read_blocks(card, lba + (at / BLOCK) as u32, to)
            .map_err(|_| "the card could not be read back")
    };
    let holds = |got: &[u8], at: usize, area: u32| {
        let mut f = Found {
            read: at as u32,
            ..Found::default()
        };
        f.look(got, run_mark(), area);
        f.wrong == 0
    };
    let many = way.is_some_and(Way::many);
    let passes = match way {
        Some(_) if many => 1 + LENGTHS.len() as u32,
        Some(_) => 2,
        None => 4,
    };
    for k in 0..passes {
        let long = if many {
            k == 0 && way.is_some_and(Way::long_ground)
        } else {
            (k ^ k >> 1 ^ round) & 1 != 0
        };
        if let Some(way) = way {
            // (the old way's ground, laid anew in the first pass's words)
            if k > 1 && way.long_ground() {
                card.runs_of(rp_drv_sdcard::ANY_RUN);
                for at in (0..ALL).step_by(LONG) {
                    rt::check_in();
                    let sent = &mut room[..LONG];
                    fill(sent, run_mark(), 512 + round * 8, at as u32);
                    to_card(card, own, lba + (at / BLOCK) as u32, sent)?;
                }
            }
            card.runs_of(if long && many {
                rp_drv_sdcard::ANY_RUN
            } else {
                way.most()
            });
        }
        let mixed = many && k > 0;
        let parts: &[usize] = if mixed {
            LENGTHS[((k + round / 2) as usize) % LENGTHS.len()]
        } else {
            &[LONG / BLOCK]
        };
        let save = parts[0] == SAVE[0];
        let piece = if save {
            SAVED
        } else if long {
            LONG
        } else {
            PIECE
        };
        let area = 512 + round * 8 + k;
        // (what a remedy takes is in its speed; [`Way::Aged`]'s is none)
        let mut before = 0;
        if k > 0 {
            let t0 = rt::ticks();
            let done = match way {
                Some(Way::Erased) => {
                    if !own.holds(lba, ALL / BLOCK) {
                        return Err("an erase outside its own file");
                    }
                    Some(card.erase(lba, (ALL / BLOCK) as u32))
                }
                Some(Way::Reselected) => Some(card.reselect()),
                Some(Way::Aged) => {
                    let more = own.whole(ERASE, 2).filter(|&l| l == lba);
                    let Some(l) = more else {
                        return Err("no second erase block in its own file");
                    };
                    pieces(round * 8 + 7, &mut room[..PIECE], &mut |at, p| {
                        to_card(card, own, l + ERASE + at, p)
                    })?;
                    Some(true)
                }
                _ => None,
            };
            if done.is_some() && way != Some(Way::Aged) {
                before = rt::ticks().wrapping_sub(t0);
            }
            if let Some(ok) = done {
                let _ = rp_logln!(
                    RunLog,
                    "group: {name} {way:?} before pass {area}: done {ok}, {} us",
                    rt::ticks().wrapping_sub(t0) / 13 * 4
                );
            }
        }
        // (a bit a piece: over 50 ms)
        let mut slow = 0u64;
        let (mut worst, mut took) = (0, before);
        for i in 0..ALL / piece {
            rt::check_in();
            let at = i * piece;
            let bit = 1u64 << i;
            if mixed {
                // (a write at a time: together they may be longer than the room)
                let (mut from, mut t) = (at, 0u32);
                for n in parts.iter().cycle() {
                    let part = &mut room[..n * BLOCK];
                    let mut tries = 0;
                    loop {
                        fill(part, run_mark(), area, from as u32);
                        let t0 = rt::ticks();
                        to_card(card, own, lba + (from / BLOCK) as u32, part)?;
                        let right = way != Some(Way::Tried) || {
                            read(card, from, part)?;
                            holds(part, from, area)
                        };
                        t = t.wrapping_add(rt::ticks().wrapping_sub(t0));
                        if right || tries == TRIES {
                            break;
                        }
                        tries += 1;
                    }
                    if tries > 0 {
                        let _ = rp_logln!(
                            RunLog,
                            "group: {name} pass {area}: {n} blocks at byte {from} sent again {tries} times (at most {TRIES})"
                        );
                    }
                    from += n * BLOCK;
                    if from >= at + piece {
                        break;
                    }
                }
                took = took.wrapping_add(t);
                worst = worst.max(t);
                slow |= if t > rt::TICK_HZ / 20 { bit } else { 0 };
                continue;
            }
            let sent = &mut room[..piece];
            fill(sent, run_mark(), area, at as u32);
            if way == Some(Way::LeftOut) && k == 1 && i == 20 {
                continue;
            }
            let t0 = rt::ticks();
            to_card(card, own, lba + (at / BLOCK) as u32, sent)?;
            let t = rt::ticks().wrapping_sub(t0);
            took = took.wrapping_add(t);
            worst = worst.max(t);
            slow |= if t > rt::TICK_HZ / 20 { bit } else { 0 };
        }
        let _ = rp_logln!(
            RunLog,
            "group: {name} commands of {} KiB: {} KB/s, the slowest {} us, {} over 50 ms",
            piece / 1024,
            kib_s(ALL, took),
            worst / 13 * 4,
            slow.count_ones()
        );
        let _ = rp_logln!(
            RunLog,
            "group: {name} pass {area} from sector {lba}, the buffer at {:#x}, the slow ones {slow:#x}",
            room.as_ptr() as usize
        );
        if mixed {
            let _ = rp_logln!(
                RunLog,
                "group: {name} pass {area}: writes of {parts:?} blocks"
            );
        }
        let mut found = Found::default();
        let mut lost = 0u64;
        for i in 0..ALL / PIECE {
            rt::check_in();
            let to = &mut room[..PIECE];
            read(card, i * PIECE, to)?;
            let was = found.wrong;
            found.look(to, run_mark(), area);
            if found.wrong != was {
                lost |= 1 << i;
                // which pass's words it holds: this round's, for that place
                let whose = (area - k..area + passes - k).find(|&a| holds(to, i * PIECE, a));
                let _ = rp_logln!(
                    RunLog,
                    "group: {name} pass {area}: piece {i} at sector {} is wrong, it holds pass {whose:?}'s",
                    lba + (i * PIECE / BLOCK) as u32
                );
            }
        }
        if way.is_some() && k > 0 {
            TOOK.with(|t| {
                if let Some(t) = t.get_mut(round as usize / 2) {
                    *t += u64::from(took);
                }
            });
        }
        let Some(way) = way else {
            judge(name, "commands", found, ALL)?;
            continue;
        };
        // One more try at each, and a look at it now and once more after
        // the others.
        LOST.with(|l| {
            if let Some(l) = l.get_mut(round as usize / 2) {
                *l = Some(l.unwrap_or(0) + lost.count_ones());
            }
        });
        let mut still = [0u64; 2];
        for (look, still) in still.iter_mut().enumerate() {
            for i in (0..ALL / PIECE).filter(|i| lost & 1 << i != 0) {
                let to = &mut room[..PIECE];
                if look == 0 {
                    fill(to, run_mark(), area, (i * PIECE) as u32);
                    to_card(card, own, lba + (i * PIECE / BLOCK) as u32, to)?;
                }
                read(card, i * PIECE, to)?;
                *still |= if holds(to, i * PIECE, area) {
                    0
                } else {
                    1 << i
                };
            }
        }
        let _ = rp_logln!(
            RunLog,
            "group: {name} {way:?} pass {area}: LOST {lost:#x}, {} bytes differ of {}, after one more try {:#x}, then {:#x}",
            found.wrong,
            found.read,
            still[0],
            still[1]
        );
    }
    Ok(())
}

/// The battery's last trusted temperature, tenths of a degree C.
static WARMTH: rt::Global<Option<i32>> = rt::Global::new(None);
pub(super) fn warmth(deci_c: Option<i32>) {
    WARMTH.with(|w| *w = deci_c);
}
/// Our mixer timed: not in a build that runs alone. It is 31 KB the OS itself
/// doesn't have, its figure stands (2026-12-28, `sound.cpu`), and with it that
/// build ended past Game Mode's line (2026-12-30).
/// Its own run asks for it by name (`RP_DRIVERTEST_ORDER=mixer`, R1339).
const MIXER: bool = ONLY && !CF_ONLY
    || option_env!("RP_DRIVERTEST_ALONE").is_none() && option_env!("RP_DRIVERTEST_ORDER").is_none();
/// That run alone, or the CF card's.
const ONLY: bool = CF_ONLY
    || match option_env!("RP_DRIVERTEST_ORDER") {
        Some(s) => matches!(s.as_bytes(), b"mixer"),
        None => false,
    };
/// The CF card's ways of reading alone ([`cf_reads`], nothing written), with
/// nobody there (`RP_DRIVERTEST_ORDER=cf`, R1159).
const CF_ONLY: bool = match option_env!("RP_DRIVERTEST_ORDER") {
    Some(s) => matches!(s.as_bytes(), b"cf"),
    None => false,
};

/// No round of [`order`] begins at this or over it, and an unattended run ends
/// ([`too_hot`]), in tenths of a degree:
/// a stop for a fault only. The Axim rests at 39.6 to 40.4 C in its dock
/// (X51v, 2026-12-28); Dell's driver calls 48.0 hot (docs/hw/battery.md).
const TOO_WARM: i32 = 480;

/// Whether the run that opened itself ends now, whatever part it is in: the
/// battery at [`TOO_WARM`] by its last trusted reading.
pub(super) fn too_hot() -> bool {
    (ON || clocksoak::ON) && WARMTH.with(|w| w.is_some_and(|c| c >= TOO_WARM))
}

/// What one order of writing did, over every round.
#[derive(Clone, Copy, Default)]
struct Tally {
    commands: u32,
    refused: u32,
    at_stop: u32,
    failed: u32,
    wrong: u32,
}

/// The file that says a card is spare, and what it holds. The old order is
/// known to lose data: no other card meets it.
const SPARE: &str = "SPARE.TXT";
const SPARE_SAYS: &[u8] = b"nothing on this card is wanted";
/// Passes a round: old new new old, or two of the new.
const PASSES: u32 = if rp_drv_pxa_mmc::EARLY_BUILD { 4 } else { 2 };

/// The rounds begun, and the tallies: the old order, the new.
static ORDERS: rt::Global<(u32, [Tally; 2])> = rt::Global::new((
    0,
    [Tally {
        commands: 0,
        refused: 0,
        at_stop: 0,
        failed: 0,
        wrong: 0,
    }; 2],
));

/// Passes of 8 MB in commands of 64 KiB in the test's own file, a
/// write's DMA started before the command (the old order) or after the
/// card's answer (the new): old new new old, the next round the other way
/// round (R1344, docs/drivers/sd-write-order-card.md). Every byte read back
/// after each pass. The file's last 4 MB are written once by the FIFO and
/// must be as they were at the end.
#[inline(never)]
fn order(name: &str, card: &mut Card, start: u32, room: &mut [u8]) -> Result<(), &'static str> {
    use rp_today::cardproof::{Found, fill};
    const HALF: u32 = (FILE / BLOCK) as u32;
    const GUARD: u32 = 1023;
    // (stopped in a round before: no later one writes)
    not_stopped()?;
    let warm = WARMTH.with(|w| *w);
    let n = ORDERS.with(|o| {
        o.0 += 1;
        o.0 - 1
    });
    if warm.is_some_and(|t| t >= TOO_WARM) {
        STOPPED.with(|s| *s = true);
        let _ = rp_logln!(
            RunLog,
            "group: {name}: {TOO_WARM} tenths of a degree or over, stopped"
        );
        return Err("too warm");
    }
    let (piece, rest) = room.split_at_mut_checked(PIECE).ok_or("no room")?;
    let work = rest.get_mut(..PIECE).ok_or("no room")?;
    {
        let mut vol = rp_fat::AnyVolume::mount(&mut *card, start).map_err(|e| e.name())?;
        if !matches!(
            vol.read_back(OWN, &mut work[..BLOCK], &mut |_| {}),
            Err(rp_fat::Error::NotFound)
        ) {
            return Err("a test file is already on the card: nothing written");
        }
        let mut says = false;
        let _ = vol.read_back(SPARE, &mut work[..BLOCK], &mut |p| {
            says |= p.starts_with(SPARE_SAYS);
        });
        if rp_drv_pxa_mmc::EARLY_BUILD && !says {
            STOPPED.with(|s| *s = true);
            let _ = rp_logln!(
                RunLog,
                "group: {name}: this card isn't marked as spare, nothing written"
            );
            return Err("not a spare card");
        }
    }
    let own = own_file(name, card, start, work, false)?;
    let lba = own
        .whole(ERASE, 3)
        .ok_or("no three erase blocks in its own file: nothing written")?;
    // (by the FIFO still)
    pieces(GUARD, piece, &mut |at, p| {
        to_card(card, &own, lba + 2 * HALF + at, p)
    })?;
    for k in 0..PASSES {
        let old = rp_drv_pxa_mmc::EARLY_BUILD && (k ^ k >> 1 ^ n) & 1 == 0;
        let area = 1024 + (n * PASSES + k) * 2;
        let was = card.write_runs().unwrap_or_default();
        let stop = card.told_at_stop();
        card.early(old);
        let (mut failed, mut took) = (0u32, 0u32);
        for i in 0..2 * FILE / PIECE {
            rt::check_in();
            let (half, at) = ((i * PIECE / FILE) as u32, i * PIECE % FILE);
            fill(piece, run_mark(), area + half, at as u32);
            // (a run that failed put the later ones on the FIFO)
            card.writes_by_dma(true);
            let t0 = rt::ticks();
            let r = to_card(card, &own, lba + (i * PIECE / BLOCK) as u32, piece);
            took = took.wrapping_add(rt::ticks().wrapping_sub(t0));
            if STOPPED.with(|s| *s) {
                break;
            }
            failed += u32::from(r.is_err());
        }
        card.early(false);
        card.writes_by_dma(false);
        not_stopped()?;
        let now = card.write_runs().unwrap_or_default();
        forget_sectors();
        let mut wrong = 0;
        for half in 0..2 {
            let mut found = Found::default();
            for i in 0..FILE / PIECE {
                rt::check_in();
                let from = lba + half * HALF + (i * PIECE / BLOCK) as u32;
                rp_hal_api::BlockDevice::read_blocks(&mut *card, from, work)
                    .map_err(|_| "the card could not be read back")?;
                found.look(work, run_mark(), area + half);
            }
            if found.wrong != 0 {
                let _ = rp_logln!(
                    RunLog,
                    "group: {name} pass {}: {} bytes wrong in half {half}, the first at {}",
                    n * PASSES + k + 1,
                    found.wrong,
                    found.first
                );
            }
            wrong += found.wrong;
        }
        let this = Tally {
            commands: now.dma.wrapping_sub(was.dma),
            refused: now.refused.wrapping_sub(was.refused),
            at_stop: card.told_at_stop().wrapping_sub(stop),
            failed,
            wrong,
        };
        let all = ORDERS.with(|o| {
            let t = &mut o.1[usize::from(!old)];
            t.commands += this.commands;
            t.refused += this.refused;
            t.at_stop += this.at_stop;
            t.failed += this.failed;
            t.wrong += this.wrong;
            *t
        });
        let _ = rp_logln!(
            RunLog,
            "group: {name} pass {} {}: {} by DMA, {} refused, {} told at the stop, {} failed, {} bytes wrong, {} KB/s; in all {} {} {} {} {}",
            n * PASSES + k + 1,
            if old { "OLD" } else { "NEW" },
            this.commands,
            this.refused,
            this.at_stop,
            this.failed,
            this.wrong,
            kib_s(2 * FILE, took),
            all.commands,
            all.refused,
            all.at_stop,
            all.failed,
            all.wrong
        );
        if !old && wrong != 0 {
            STOPPED.with(|s| *s = true);
            let _ = rp_logln!(RunLog, "group: {name}, the NEW order: {WRONG}");
            return Err(WRONG);
        }
    }
    compare(name, "untouched part", card, lba + 2 * HALF, GUARD, work)?;
    let mut vol = rp_fat::AnyVolume::mount(card, start).map_err(|e| e.name())?;
    if let Err(e) = vol.remove(OWN) {
        let _ = rp_logln!(RunLog, "group: {name} {OWN} is still there: {}", e.name());
    }
    let _ = rp_logln!(RunLog, "group: {name} round {} over", n + 1);
    Ok(())
}

/// Nothing more once a write was refused for its place.
fn not_stopped() -> Result<(), &'static str> {
    if STOPPED.with(|s| *s) {
        Err("writes were stopped")
    } else {
        Ok(())
    }
}

/// The OS's ordinary files over the SD card, written by DMA where their
/// bytes lie on a cache line and by the FIFO where not (R1272).
#[inline(never)]
fn everyday(card: &mut Card, start: u32, room: &mut [u8]) -> Result<(), &'static str> {
    use rp_today::cardproof;
    let t0 = rt::ticks();
    let (k, r) = cardproof::everyday(card, start, room, run_mark(), &mut || {
        rt::check_in();
        forget_sectors();
    });
    let _ = rp_logln!(
        RunLog,
        "group: SD files: {} written, {} read back whole, {} bytes compared, {} in {} ms; free {} before, {} after",
        k.writes,
        k.looks,
        k.bytes,
        r.err().unwrap_or("0 wrong"),
        rt::ticks().wrapping_sub(t0) / 3_250,
        k.free.0,
        k.free.1
    );
    if r == Err(cardproof::WRONG) {
        STOPPED.with(|s| *s = true);
        let _ = rp_logln!(RunLog, "group: SD files: {WRONG}");
    }
    r
}

/// First 4 MB inside a file of the test's own, compared byte for byte: only then two
/// 4 MB files written in 64 KB pieces, both read back and compared, both
/// removed: `rp-wmbench`'s own test under Windows Mobile (the second file
/// there to push the first out of its cache), through the OS's own card and
/// volume. A byte wrong anywhere ends it there, the files left.
fn files(
    name: &str,
    card: &mut Card,
    start: u32,
    room: &mut [u8],
    round: u32,
    on: bool,
    way: Option<Way>,
) -> Result<(), &'static str> {
    let (piece, rest) = room.split_at_mut_checked(PIECE).ok_or("no room")?;
    let work = rest.get_mut(..PIECE).ok_or("no room")?;
    // One already there is a run that didn't finish: never written over.
    {
        let mut vol = rp_fat::AnyVolume::mount(&mut *card, start).map_err(|e| e.name())?;
        for path in [FILES[0], FILES[1], OWN] {
            if !matches!(
                vol.read_back(path, &mut work[..BLOCK], &mut |_| {}),
                Err(rp_fat::Error::NotFound)
            ) {
                return Err("a test file is already on the card: nothing written");
            }
        }
    }
    let end = own_file(name, card, start, work, on).and_then(|own| {
        let lba = own
            .whole(ERASE, 1)
            .ok_or("no whole erase block in its own file: nothing written")?;
        pieces(round * 8, piece, &mut |at, p| {
            to_card(card, &own, lba + at, p)
        })?;
        compare(name, "proof", card, lba, round * 8, work)?;
        timed(name, card, start, piece, work, round)?;
        placed(name, card, &own, piece, work, round)?;
        Ok(own)
    });
    let end = end.and_then(|own| lengths(name, card, &own, room, round, way));
    if STOPPED.with(|s| *s) {
        return end;
    }
    let mut vol = rp_fat::AnyVolume::mount(card, start).map_err(|e| e.name())?;
    for path in [FILES[0], FILES[1], OWN] {
        match vol.remove(path) {
            Ok(()) | Err(rp_fat::Error::NotFound) => {}
            Err(e) => {
                let _ = rp_logln!(RunLog, "group: {name} {path} is still there: {}", e.name());
            }
        }
    }
    end
}

/// [`files`]' two files.
fn timed(
    name: &str,
    card: &mut Card,
    start: u32,
    piece: &mut [u8],
    work: &mut [u8],
    round: u32,
) -> Result<(), &'static str> {
    let mut vol = rp_fat::AnyVolume::mount(card, start).map_err(|e| e.name())?;
    for (k, path) in FILES.into_iter().enumerate() {
        rt::check_in();
        let area = round * 8 + 1 + k as u32;
        let t0 = rt::ticks();
        let s = vol.stage(path, FILE, work).map_err(|e| e.name())?;
        let at = s.lba;
        let worst = pieces(area, piece, &mut |n, p| {
            vol.stage_write(&s, n, p).map_err(|e| e.name())
        })?;
        vol.commit(path, s, work).map_err(|e| e.name())?;
        let speed = kib_s(FILE, rt::ticks().wrapping_sub(t0));
        let _ = rp_logln!(RunLog, "group: {name} write 4096 KiB: {speed} KB/s");
        let _ = rp_logln!(
            RunLog,
            "group: {name} that write: from sector {at}, {} into an erase block, the slowest piece {} us",
            at % ERASE,
            worst / 13 * 4
        );
    }
    for (k, path) in FILES.into_iter().enumerate() {
        forget_sectors();
        let mut found = rp_today::cardproof::Found::default();
        let mut took = 0u32;
        let mut t0 = rt::ticks();
        let r = vol.read_back(path, work, &mut |p| {
            // (the check isn't part of the time)
            took = took.wrapping_add(rt::ticks().wrapping_sub(t0));
            rt::check_in();
            found.look(p, run_mark(), round * 8 + 1 + k as u32);
            t0 = rt::ticks();
        });
        r.map_err(|e| e.name())?;
        if k == 0 {
            let speed = kib_s(found.read as usize, took);
            let _ = rp_logln!(
                RunLog,
                "group: {name} read {} KiB: {speed} KB/s, {} bytes differ",
                found.read / 1024,
                found.wrong
            );
        }
        judge(name, path, found, FILE)?;
    }
    Ok(())
}

/// The light's counts seen so far, a bit each, and its dimmest in
/// hundredths of its floor (one count, the picture whole).
static LIGHT: rt::Global<([u32; 14], u32)> = rt::Global::new(([0; 14], u32::MAX));

/// The light's register at `counts` with the picture at `picture`: how many
/// levels it has had and the dimmest, a line when either changes (R1488: the
/// records take what the log states, not what is worked out from it later).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn light_seen(counts: u32, picture: u32) {
    if counts == 0 {
        return;
    }
    let new = LIGHT.with(|(seen, least)| {
        let was = (seen.iter().map(|w| w.count_ones()).sum::<u32>(), *least);
        if let Some(w) = seen.get_mut(counts as usize / 32) {
            *w |= 1 << (counts % 32);
        }
        *least = (*least).min(counts * picture * 100 / rp_drv_pxa_pwm::PICTURE_FULL);
        let now = (seen.iter().map(|w| w.count_ones()).sum::<u32>(), *least);
        (now != was).then_some(now)
    });
    if let Some((levels, least)) = new {
        let _ = rp_logln!(
            RunLog,
            "group: the light has had {levels} levels, the dimmest {}.{:02} of its floor",
            least / 100,
            least % 100
        );
    }
}

/// Asked for: 1 the 2D engine's round, 2 the 3D core's, 4 the board chip's
/// read ([`pass`]), 8 the screen's refresh.
static WANT: rt::Global<u8> = rt::Global::new(0);
/// Dell's tests time 20 of each.
const TIMES: u32 = 20;
/// A frame of nothing new: the scene's change alone.
static STILL: rp_draw::Frame = rp_draw::Frame::new();

/// The 2700G's two engines timed inside the OS, at whatever clock it runs
/// them, between two of its own frames: nothing in flight, so nothing of
/// the OS's waits or is drawn over.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn engines(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    clock: &mut TickClock,
    shell: &mut Shell,
    room: &mut [u32],
) {
    if ONLY {
        return;
    }
    let want = WANT.with(|w| *w) & !4;
    if want == 0 || gfx.busy() || gfx.commit_pending() || !gfx.planes_clear(clock) {
        return;
    }
    if want & 1 != 0 {
        WANT.with(|w| *w &= !1);
        two_d(gfx);
    } else if want & 16 != 0 {
        WANT.with(|w| *w &= !16);
        bus(gfx);
    } else if want & 8 != 0 {
        WANT.with(|w| *w &= !8);
        refresh(gfx);
        return;
    } else {
        WANT.with(|w| *w &= !2);
        // (first, so the textured one shows the chip is the OS's again)
        if let Err(e) = small3d::round(gfx, room) {
            let _ = rp_logln!(RunLog, "group: 3D small triangles: no figure, {e}");
        }
        if let Err(e) = three_d(gfx, clock) {
            let _ = rp_logln!(RunLog, "group: 3D not timed ({e:?})");
        }
    }
    shell.redraw_all();
}

/// The 2700G's bus at Windows Mobile's timing, then at ours
/// ([`rp_today::bustiming`], shown on the X51v by `rp-cs3bus` alone): the
/// picture not on screen written and read back in six patterns, then read
/// whole for its speed, and the timing found put back after each.
///
/// Rule 0: the usual proof of a bus timing is a test program with the machine
/// to itself. Here it is asked inside the OS, sound and screen going, where
/// the switch would live; and the two timings one after the other, so the
/// gain is a figure and not a memory of another day's run.
#[inline(never)]
fn bus(gfx: &mut Graphics<'static, Mmio, Vram>) {
    use rp_drv_mbx_display::clock::{CS3_OURS, CS3_WM};
    use rp_hal_pxa27x::{buscheck, diag};
    const WORDS: usize = (W * H) as usize / 2;
    let was = diag::msc1();
    let of = |c: (u32, u32, u32)| diag::cs3_vlio(was, c.0, c.1, c.2);
    // (either is the full clock's: at any other the chip isn't at it)
    if of(CS3_WM) != Some(was) && of(CS3_OURS) != Some(was) {
        let _ = rp_logln!(
            RunLog,
            "group: 2700G bus: MSC1 {was:#x} is not the full clock's, nothing changed"
        );
        return;
    }
    let d = gfx.two_d();
    d.settle();
    let front = d.front();
    let [s0, s1] = d.screens();
    let back = if front == s0 { s1 } else { s0 };
    if !d.finish() {
        let _ = rp_logln!(RunLog, "group: 2700G bus: the 2D engine never finished");
        return;
    }
    for (name, c) in [("Windows Mobile's", CS3_WM), ("ours", CS3_OURS)] {
        rt::check_in();
        let mem = core::cell::RefCell::new(d.parts().1);
        let _ = diag::set_cs3_vlio(c.0, c.1, c.2);
        let r = buscheck::check(
            back as u32,
            WORDS,
            |k, w| mem.borrow_mut().store(back + 4 * k, &[w]),
            |k| mem.borrow().load(back + 4 * k),
            || {
                mem.borrow_mut().sync();
                rt::check_in();
            },
        );
        let t0 = rt::ticks();
        for k in 0..WORDS {
            let _ = core::hint::black_box(mem.borrow().load(back + 4 * k));
        }
        let took = rt::ticks().wrapping_sub(t0);
        mem.borrow_mut().sync();
        diag::put_msc1(was);
        let _ = rp_logln!(
            RunLog,
            "group: 2700G bus at {name} timing: {} of {} words wrong, a picture read in {} us{}; MSC1 {:#x} again",
            r.misses,
            r.transfers,
            took / 13 * 4,
            if r.passed() { "" } else { ": NOT RIGHT" },
            diag::msc1()
        );
    }
    d.screen_taken();
}

/// What a way of reading the CF card gave: a sum of [`FILE`] bytes from
/// sector `lba` and the ticks they took.
fn cf_read(c: &mut CfDisk, lba: u32, piece: &mut [u8]) -> Result<(u32, u32), &'static str> {
    let (mut sum, mut took) = (0x811C_9DC5u32, 0u32);
    for i in 0..FILE / PIECE {
        rt::check_in();
        let t0 = rt::ticks();
        rp_hal_api::BlockDevice::read_blocks(c, lba + (i * PIECE / BLOCK) as u32, piece)
            .map_err(|_| "the card refused a read")?;
        took = took.wrapping_add(rt::ticks().wrapping_sub(t0));
        for w in piece.chunks_exact(4) {
            let w = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            sum = (sum ^ w).wrapping_mul(0x0100_0193).rotate_left(5);
        }
    }
    Ok((sum, took))
}

/// The CF card read each way it can be, at the socket's timing as found and
/// then at the one measured for this card, the same 4 MB each time and its
/// sum held to the plain way's. Nothing is written, by this or meanwhile: the
/// loop is here until the old timing and the plain way are back.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn cf_reads(card: &mut Card, start: u32, room: &mut [u8]) -> Result<(), &'static str> {
    use rp_drv_cf::{ReadPath, SocketTiming as _, Tuned};
    if switches::moved(card) {
        return Err("the card moved");
    }
    let off = room.as_ptr().align_offset(32);
    let piece = room.get_mut(off..off + PIECE).ok_or("no room")?;
    let Card::Cf(c) = card else {
        return Err("no card");
    };
    let (was, path) = (CfSocket.read(), c.read_path());
    let _ = rp_logln!(RunLog, "group: CF reading: begun, the socket at {was:#x}");
    c.prove_window();
    c.try_dma();
    let best = c.read_path();
    let mut right = None;
    let mut all = Ok(());
    'both: for tuned in [false, true] {
        if tuned {
            let t = c.tune(&mut CfSocket);
            let _ = rp_logln!(RunLog, "group: CF reading: its own timing: {t:x?}");
            if !matches!(t, Tuned::Applied { .. }) {
                break;
            }
        }
        for way in [ReadPath::Port16, ReadPath::Window32, ReadPath::Dma] {
            if way > best || !c.set_read_path(way) {
                let _ = rp_logln!(RunLog, "group: CF reading by {}: not offered", way.name());
                continue;
            }
            match cf_read(c, start, piece) {
                Ok((sum, took)) => {
                    let same = *right.get_or_insert(sum) == sum && c.read_path() == way;
                    let _ = rp_logln!(
                        RunLog,
                        "group: CF reading by {} at {:#x}: {} KB/s, {}",
                        way.name(),
                        CfSocket.read(),
                        kib_s(FILE, took),
                        if same {
                            "the same bytes"
                        } else {
                            "NOT THE SAME"
                        }
                    );
                    if !same {
                        all = Err("a way of reading gave other bytes");
                        break 'both;
                    }
                }
                Err(e) => {
                    all = Err(e);
                    break 'both;
                }
            }
        }
    }
    set_cf_timing(was);
    let _ = c.set_read_path(path);
    let back = cf_read(c, start, piece).map(|(sum, _)| Some(sum) == right);
    let _ = rp_logln!(
        RunLog,
        "group: CF reading: the socket at {:#x} again, the card {}",
        CfSocket.read(),
        if back == Ok(true) {
            "reads the same"
        } else {
            "DOES NOT READ THE SAME"
        }
    );
    if back != Ok(true) {
        // (nothing of this test's is written to a card that reads wrong)
        STOPPED.with(|s| *s = true);
    }
    all
}

/// The panel's pictures a second, by the scan's own line counter: from one
/// start of a picture to the start 100 pictures on.
fn refresh(gfx: &mut Graphics<'static, Mmio, Vram>) {
    let regs = &mut gfx.two_d().parts().0.regs;
    let began = rt::ticks();
    let (mut was, mut first, mut n) = (0, None, 0u32);
    while n < 100 && rt::ticks().wrapping_sub(began) < 4 * rt::TICK_HZ {
        rt::check_in();
        let line = rp_drv_mbx_display::scan_line(regs);
        // (half a screen back: a wrap, not two reads out of step)
        if line + 300 < was {
            match first {
                None => first = Some(rt::ticks()),
                Some(_) => n += 1,
            }
        }
        was = line;
    }
    let t = first.map_or(0, |f| rt::ticks().wrapping_sub(f));
    let _ = if n < 100 {
        rp_logln!(
            RunLog,
            "group: screen refresh: {n} pictures in 4 s, no figure"
        )
    } else {
        let centi = u64::from(n) * 100 * u64::from(rt::TICK_HZ) / u64::from(t.max(1));
        rp_logln!(
            RunLog,
            "group: screen refresh: {centi} centi-Hz over {n} pictures"
        )
    };
}

/// `rp-cpldbus`'s read: 10,000 of the board chip's first register, read
/// there at every timing on the X51v; nothing written.
fn chip(cpld: &mut rp_audio_x51v::BoardCpld) {
    const READS: u32 = 10_000;
    let t0 = rt::ticks();
    for _ in 0..READS {
        let _ = cpld.read(0);
    }
    let t = rt::ticks().wrapping_sub(t0);
    let ns = u64::from(t) * 1_000_000_000 / u64::from(rt::TICK_HZ) / u64::from(READS);
    let _ = rp_logln!(RunLog, "group: board chip read: {ns} ns over {READS} reads");
}

/// `rp-wmbench`'s gdi_fill_screen and gdi_bitblt_screen: 20 whole-screen
/// fills, then 20 copies, each set timed to its last pixel. Into the picture
/// not on screen, which the copies leave the same as the one shown.
fn two_d(gfx: &mut Graphics<'static, Mmio, Vram>) {
    use rp_drv_blit2d as cmd;
    let d = gfx.two_d();
    d.settle();
    let front = d.front();
    let [s0, s1] = d.screens();
    let back = if front == s0 { s1 } else { s0 };
    let all = (0, 0, W as u16, H as u16);
    for what in ["fill", "copy"] {
        rt::check_in();
        let mut ok = d.finish();
        let t0 = rt::ticks();
        for i in 0..TIMES {
            let stride = W as usize * 2;
            ok &= if what == "fill" {
                let c = if i % 2 == 0 { 0xFFFF } else { 0 };
                cmd::fill(cmd::Format::RGB565, back, stride, all, c)
                    .is_some_and(|w| d.parts().0.submit(&w).is_ok())
            } else {
                cmd::copy(
                    cmd::Format::RGB565,
                    (back, stride),
                    (front, stride),
                    (0, 0),
                    all,
                    0,
                )
                .is_some_and(|(w, n)| d.parts().0.submit(&w[..n]).is_ok())
            };
        }
        ok &= d.finish();
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        let _ = rp_logln!(
            RunLog,
            "group: 2D {what}: {} ns a screen, {TIMES} of them, into the picture at {back:#x}{}",
            us * (1000 / TIMES),
            if ok { "" } else { ": STALLED, no figure" }
        );
    }
}

/// `rp-wmprobe`'s "RGB565 texture bilinear": its picture over the whole
/// screen, filtered, 20 frames cleared, drawn and shown back to back, by the
/// graphics service every page of the OS uses.
fn three_d(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    clock: &mut TickClock,
) -> Result<(), rp_graphics::Error> {
    // a 256 x 256 picture of 16 bits, and its share of the pool
    let c = gfx.client(256 << 10).ok_or(rp_graphics::Error::NoMemory)?;
    let r = textured(gfx, clock, c);
    while matches!(gfx.poll(clock), Step::Wait(_)) {}
    let shut = gfx.close_scene(c);
    let _ = gfx.close(c);
    if r.is_ok() && shut.is_err() {
        return shut;
    }
    r
}

fn textured(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    clock: &mut TickClock,
    c: rp_graphics::ClientId,
) -> Result<(), rp_graphics::Error> {
    use rp_graphics::{Error, Fill, Quad};
    let tex = gfx.upload_texture_from(c, 5, rp_mbx3d_render::format::RGB565, &|x, y| {
        ((x >> 3) << 11 | ((x + y) >> 2 & 63) << 5 | y >> 3) as u16
    })?;
    gfx.open_scene(c, 0, 0, W as u16, H as u16)?;
    gfx.set_background(c, Some(0xFF00_0000))?;
    // (alike frames, as the ring's: straight into the screen, one a refresh)
    gfx.scene_steady(c, true);
    let (mut t0, mut worst, mut last) = (0, 0, 0);
    // the first sets the core up: not one of the 20
    for i in 0..=TIMES {
        rt::check_in();
        let mut fill = Fill::texture(tex);
        if let Fill::Texture { tint, linear, .. } = &mut fill {
            // (a scene not changed isn't drawn again: a shade nobody sees)
            (*tint, *linear) = (0xFFFF_FFFE | i & 1, true);
        }
        gfx.set(c, 0, Some(&Quad::rect(0, 0, W as i32, H as i32, fill)))?;
        let mut st = gfx.frame(&STILL, clock)?;
        let from = rt::ticks();
        while let Step::Wait(_) = st {
            if rt::ticks().wrapping_sub(from) > rt::TICK_HZ {
                return Err(Error::Busy);
            }
            st = gfx.poll(clock);
        }
        if st == Step::Recovered {
            let _ = rp_logln!(
                RunLog,
                "group: 3D frame {i} hung and was recovered: no figure"
            );
            return Ok(());
        }
        let now = rt::ticks();
        if i == 0 {
            t0 = now;
        } else {
            worst = worst.max(now.wrapping_sub(last));
        }
        last = now;
    }
    let us = |t: u32| t / 13 * 4;
    let total = us(last.wrapping_sub(t0));
    let _ = rp_logln!(
        RunLog,
        "group: 3D textured: {} us a frame ({TIMES} frames drawn and shown in {total} us, the slowest {})",
        total / TIMES,
        us(worst)
    );
    Ok(())
}

/// The sends: whether the mode the chip has beside Bluetooth is what holds
/// them back (1,809 and 1,878 kbit/s in the OS, 2026-12-28; 3,530 without
/// Bluetooth's radio on).
const SENDS: u8 = 6;

/// Wi-Fi's part: `rp-wmudp`'s four figures with the OS's own Wi-Fi. The idle
/// current is [`CURRENT`]'s, out of the dock; these three need no battery.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AirStep {
    /// Not asked for, or done.
    Over,
    /// Off, then on; joined from there.
    Off,
    On,
    /// The datagrams out.
    Send,
    /// The PC's datagrams counted ([`heard`]).
    Listen,
}

struct AirTest {
    step: AirStep,
    n: u8,
    /// The step's start, ms (0: not begun).
    at: u64,
    asked: u32,
    up: bool,
    /// Who knocked, to be answered.
    knock: Option<([u8; 4], u16)>,
    burst: Burst,
}

/// The PC's datagrams (tools/wmbench/udp-send.py), 5 s from the first.
struct Burst {
    first: Option<(u32, u32)>,
    last: u32,
    n: u32,
    top: u32,
    told: bool,
}

const QUIET: Burst = Burst {
    first: None,
    last: 0,
    n: 0,
    top: 0,
    told: false,
};

static AIR: rt::Global<AirTest> = rt::Global::new(AirTest {
    step: AirStep::Over,
    n: 0,
    at: 0,
    asked: 0,
    up: false,
    knock: None,
    burst: QUIET,
});

/// Three joins and three sends, as Dell's.
const ROUNDS: u8 = 3;
const OFF_MS: u64 = 5_000;
const JOIN_MS: u64 = 60_000;
const LISTEN_MS: u64 = 60_000;
/// The PC's datagrams: its port, their size (udp-send.py).
pub(crate) const PORT: u16 = 47151;
const DATAGRAM: usize = 1400;

/// Wi-Fi's part, a look a pass.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn air(wifi: Option<&mut crate::oswifi::Wifi>, now: u64) {
    if ONLY {
        return;
    }
    use crate::oswifi::queue;
    use rp_app::radio::Ask;
    let up = wifi.as_deref().is_some_and(crate::oswifi::Wifi::is_up);
    let (step, n, at, asked) = AIR.with(|a| {
        a.up = up;
        (a.step, a.n, a.at, a.asked)
    });
    let go = |step, n, at| AIR.with(|a| (a.step, a.n, a.at) = (step, n, at));
    match step {
        AirStep::Over => {}
        AirStep::Off if at == 0 => {
            queue(Ask::WifiPower(false));
            go(step, n, now.max(1));
        }
        AirStep::Off if now - at >= OFF_MS && !up => {
            AIR.with(|a| a.asked = rt::ticks());
            queue(Ask::WifiPower(true));
            go(AirStep::On, n, now);
        }
        AirStep::On if up => {
            let _ = rp_logln!(
                RunLog,
                "group: wi-fi join {}: {} ms from on to an address",
                n + 1,
                ms(asked)
            );
            if n + 1 < ROUNDS {
                go(AirStep::Off, n + 1, 0);
            } else {
                go(AirStep::Send, 0, now);
            }
        }
        AirStep::Off | AirStep::On if now - at >= JOIN_MS => {
            let _ = rp_logln!(RunLog, "group: wi-fi: no address in 60 s, not measured");
            go(AirStep::Over, 0, 0);
        }
        // (a rest between, the screen drawn and the ring read)
        AirStep::Send if now - at >= 2_000 => {
            if let Some(w) = wifi {
                // (with room made for Bluetooth and without, by turns, so a
                // busier minute falls on both)
                w.trial_send(now, matches!(n % 4, 0 | 3));
            }
            if n + 1 < SENDS {
                go(step, n + 1, now + 2_000);
            } else {
                AIR.with(|a| a.burst = QUIET);
                let _ = rp_logln!(RunLog, "group: wi-fi listens for the PC");
                go(AirStep::Listen, 0, now);
            }
        }
        AirStep::Listen if AIR.with(|a| a.knock.is_some()) => {
            if let (Some(w), Some(to)) = (wifi, AIR.with(|a| a.knock.take())) {
                w.trial_answer(to, now);
            }
        }
        AirStep::Listen if now - at >= LISTEN_MS => {
            if n == 0 {
                let _ = rp_logln!(RunLog, "group: wi-fi: nothing came from the PC");
            }
            go(AirStep::Over, 0, 0);
        }
        _ => {}
    }
}

/// A packet Wi-Fi took: whether it is one of the PC's test datagrams, which
/// keep the radio awake as any program's exchange does.
pub(crate) fn heard(ethertype: u16, p: &[u8]) -> bool {
    if ethertype != 0x0800 || AIR.with(|a| a.step != AirStep::Listen) {
        return false;
    }
    let Ok(ip) = rp_net::ip::parse(p) else {
        return false;
    };
    let Ok((from, port, data)) = rp_net::ip::parse_udp(&ip) else {
        return false;
    };
    if port == PORT && data == b"rp?" {
        AIR.with(|a| a.knock = Some((ip.src, from)));
        return true;
    }
    let Some(number) = data.first_chunk::<4>().map(|b| u32::from_le_bytes(*b)) else {
        return false;
    };
    if port != PORT {
        return false;
    }
    let now = rt::ticks();
    let done = AIR.with(|a| {
        let b = &mut a.burst;
        // (3 s of silence between two bursts)
        if b.n > 0 && now.wrapping_sub(b.last) > 2 * rt::TICK_HZ {
            *b = QUIET;
        }
        b.last = now;
        let (t0, first) = *b.first.get_or_insert((now, number));
        if b.told {
            return None;
        }
        if now.wrapping_sub(t0) < 5 * rt::TICK_HZ {
            b.n += 1;
            b.top = b.top.max(number);
            return None;
        }
        b.told = true;
        a.n += 1;
        Some((a.n, b.n, (b.top - first + 1).saturating_sub(b.n)))
    });
    if let Some((k, n, lost)) = done {
        let _ = rp_logln!(
            RunLog,
            "group: wi-fi receive {k}: {n} datagrams, {lost} lost, in 5000 ms: {} kbit/s",
            u64::from(n) * DATAGRAM as u64 * 8 / 5_000
        );
    }
    true
}
