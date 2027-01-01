//! The battery running out, off the dock (R707, ADR-0031 "A battery running
//! out"): what `rp_drv_battmeter::last` asks for, done. Unsaved changes go to
//! the card from 10% on without waiting for a still moment, a recording ends
//! while the card surely still has power, and at 0% the song is held and the
//! radios go off; the dock's power brings both back.
//!
//! Rule 0. Windows Mobile shows a notice and leaves what plays playing. Ours
//! ends only what drains the battery, says so in the log, and undoes it.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_battmeter::last::{Do, Last};
use rp_player::engine::Os as _;

static LAST: rt::Global<Last> = rt::Global::new(Last::NEW);
/// What the empty battery ended, to bring back: the song (heard on the
/// speaker), Bluetooth.
static ENDED: rt::Global<(bool, bool)> = rt::Global::new((false, false));

/// The external power's pin: 0 with power in (docs/hw/battery.md).
const POWER_IN: u8 = 11;

/// The emulator's check (`RP_TODAY_PLAY_DRAIN`, `cargo xtask emu-runout`):
/// its X51v is always on power, so a battery is played.
const PLAYED: bool = option_env!("RP_TODAY_PLAY_DRAIN").is_some();
/// The played battery: until when (s), its voltage under 300 mA (0: on the
/// dock's power). A quarter full, a sag to nothing for one reading, back;
/// then 9%, 4%, empty; docked at the end.
const DRAIN: [(u64, u32); 7] = [
    (90, 3_690),
    (127, 3_000),
    (185, 3_690),
    (200, 3_610),
    (215, 3_570),
    (240, 3_440),
    (u64::MAX, 0),
];

fn drain_mv(now_ms: u64) -> u32 {
    DRAIN
        .iter()
        .find(|d| now_ms / 1000 < d.0)
        .map_or(0, |d| d.1)
}

/// Reading `r`, or the check's in its place.
pub(super) fn played(r: crate::osbatt::Reading, now_ms: u64) -> crate::osbatt::Reading {
    if !PLAYED {
        return r;
    }
    let mv = drain_mv(now_ms);
    crate::osbatt::Reading {
        mv: if mv == 0 { 3_900 } else { mv },
        ma: if mv == 0 { 0 } else { 300 },
        ..r
    }
}

/// Whether changes go to the card at once, moving or not.
pub(super) fn saving() -> bool {
    LAST.with(|l| l.saving())
}

/// Before each pass of the gauge: power come or gone is read at once, not at
/// the next reading's time.
pub(super) fn power_look(
    gpio: &rp_audio_x51v::SharedGpio,
    gauge: &mut crate::osbatt::Gauge,
    now_ms: u64,
) {
    let on = if PLAYED {
        drain_mv(now_ms) == 0
    } else {
        !gpio.borrow_mut().read(POWER_IN)
    };
    if LAST.with(|l| l.power_in(on)) {
        gauge.soon();
    }
}

/// Reading `r` at `level`, in `doubt` or not: what it asks for, and the next
/// reading's time.
pub(super) fn reading(
    r: &crate::osbatt::Reading,
    level: u8,
    doubt: bool,
    gauge: &mut crate::osbatt::Gauge,
    now_ms: u64,
) -> Do {
    let docked = r.docked();
    let (was, d, next) = LAST.with(|l| {
        let was = l.saving();
        let d = l.reading(level, r.mv, docked);
        (was, d, l.next_ms(level, docked, doubt))
    });
    gauge.next_at(now_ms + grouptest::every(next));
    if doubt {
        let _ = rp_logln!(
            RunLog,
            "battery: {} mV says empty: read again in 5 s, nothing ended",
            r.mv
        );
    }
    if d.save && !was {
        let _ = rp_logln!(
            RunLog,
            "battery: low ({level}%, {} mV): changes go to the card at once from here",
            r.mv
        );
    }
    d
}

/// What a reading asked for, done.
#[inline(never)]
// cold: a few times a battery (built for size)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn act(
    d: Do,
    recording: &mut Recording,
    card: &mut Option<(Card, u32)>,
    shell: &mut Shell,
    now_ms: u64,
) {
    if d.recording && recording.to_card() {
        let _ = rp_logln!(
            RunLog,
            "battery: the recording ended and saved, nearly empty"
        );
        rec_stop(recording, card, shell, now_ms);
    }
    if d.end || d.back {
        sound::with(|p| sound::bt(|bt| end_or_back(d.end, p.music, card, bt, now_ms as u32)));
    }
    if PLAYED && d.save {
        OWED.with(|o| *o = o.or(Some(true)));
    }
    // (the lines above with it, and what a card write left to program)
    if d.save || d.end {
        rp_hal_x51v::cardsink::flush();
        if let Some((c, _)) = card.as_mut() {
            c.settle_sent();
        }
    }
}

/// Whether the check's change is still to be made; `None` before the battery
/// is low.
static OWED: rt::Global<Option<bool>> = rt::Global::new(None);

/// The check's own unsaved change, once, its card must hold it: made as
/// something moves (the lyrics roll for a part of each line, and one made
/// between two lines showed nothing, 2026-12-30).
pub(super) fn owe(shell: &mut Shell, still: bool) {
    use rp_pim::store::{Kind, tag};
    if PLAYED
        && !still
        && OWED.with(|o| *o == Some(true))
        && let Some(s) = shell.pim()
    {
        OWED.with(|o| *o = Some(false));
        let put = s.put(Kind::Task, None, &[(tag::TITLE, b"Runout kept")]);
        let _ = rp_logln!(RunLog, "battery: the check's change made: {}", put.is_ok());
    }
}

/// The check only: a change written, and whether anything moved then.
pub(super) fn wrote(still: bool) {
    if PLAYED {
        let _ = rp_logln!(RunLog, "battery: a change on the card, all still {still}");
    }
}

/// The song held and Bluetooth off (`end`), or both back.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn end_or_back(
    end: bool,
    music: &mut Option<Music>,
    card: &mut Option<(Card, u32)>,
    mut bt: Option<&mut Bt>,
    now: u32,
) {
    use rp_app::radio::Ask;
    let plays = |m: &Music| {
        (m.song.is_some() || m.film.is_some()) && !m.paused
            // (a stream paused on the PC: "pause" there would start it)
            && !(m.radio && m.os.radio_song(&mut []).1)
    };
    if end {
        let playing = music.as_ref().is_some_and(plays);
        let headset = bt.as_deref().is_some_and(hs_up);
        let on = bt
            .as_deref()
            .is_some_and(|b| b.port.is_some() || b.deferred == Some(Ask::Power(true)));
        if playing {
            music_button(b"pause", music, card, bt.as_deref_mut(), now);
        }
        if on && let Some(b) = bt {
            b.deferred = Some(Ask::Power(false));
        }
        // a song that went to a headset never comes back on the speaker
        // aloud (`music_pass`'s rule)
        ENDED.with(|e| *e = (playing && !headset, on));
        let _ = rp_logln!(
            RunLog,
            "battery: empty: song held {playing}, bluetooth off {on}"
        );
        return;
    }
    let (song, on) = ENDED.with(core::mem::take);
    if on && let Some(b) = bt.as_deref_mut() {
        b.deferred = Some(Ask::Power(true));
    }
    let song = song
        && music
            .as_ref()
            .is_some_and(|m| m.paused && (m.song.is_some() || m.film.is_some()));
    if song {
        music_button(b"pause", music, card, bt, now);
    }
    let _ = rp_logln!(
        RunLog,
        "battery: on power again: song goes on {song}, bluetooth back {on}"
    );
}
