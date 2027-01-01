//! The battery's savings allowed, once the start is over (R659, ADR-0031's
//! amendment "The savings in a kit"): what the card says of the last start is
//! `rp_today::savings`'s, the switch every saving asks is
//! `rp_hal_x51v::savings`'s, when is here.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_bt::bonds::Keep;
use rp_hal_x51v::savings as parts;
use rp_today::savings::{Kept, OFF_PATH, PATH, PROVEN_MS, Start, start};

/// The start's reads and first frames are over by then.
const AT_MS: u64 = 8_000;

enum At {
    /// Not decided yet.
    Waits,
    /// On since so long, its mark on the card.
    Trying(u64, Kept),
    /// Nothing left to do in this run.
    Done,
}

static AT: rt::Global<At> = rt::Global::new(At::Waits);

/// This kit's number for the mark: the minute it was built.
fn kit() -> u32 {
    env!("RP_TODAY_UTC_MIN").parse().unwrap_or(0)
}

/// Once a pass, `still`: nothing moves, so the card may be used.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn pass(
    still: bool,
    shell: &mut Shell,
    card: &mut Option<(Card, u32)>,
    gpio: &rp_audio_x51v::SharedGpio,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare: &mut Option<rp_audio_x51v::BoardCpld>,
    now_ms: u64,
) {
    if parts::KIT == 0 || !still || card.is_none() {
        return;
    }
    let due = AT.with(|a| match a {
        At::Waits => (now_ms >= AT_MS).then_some(None),
        At::Trying(from, k) => (now_ms.wrapping_sub(*from) >= PROVEN_MS).then_some(Some(*k)),
        At::Done => None,
    });
    let Some(due) = due else { return };
    let mut files = OsFiles(card);
    if let Some(k) = due {
        let ok = files.write(PATH, &k.good().bytes());
        let _ = rp_logln!(RunLog, "savings: the start is good, kept {ok}");
        AT.with(|a| *a = At::Done);
        return;
    }
    AT.with(|a| *a = At::Done);
    let mut kept = [0u8; 5];
    let read = files.read(PATH, &mut kept);
    // (any file of the name, whatever is in it)
    let off = files.read(OFF_PATH, &mut [0u8; 512]).is_some();
    match start(read, kept, off, kit()) {
        Start::On(k) => {
            // the mark is on the card before the first of them comes on
            if !files.write(PATH, &k.bytes()) {
                let _ = rp_logln!(RunLog, "savings: off, the card took no mark");
                return;
            }
            parts::allow(parts::KIT);
            unused::allowed();
            if let Some(a) = audio.as_mut() {
                a.board_mut().lines_low();
            }
            if let Some(c) = cpld_of(audio, spare) {
                rp_wifi_x51v::rest(&mut gpio.borrow_mut(), c);
            }
            AT.with(|a| *a = At::Trying(now_ms, k));
            let _ = rp_logln!(RunLog, "savings: on ({:#04x}) from {now_ms} ms", parts::KIT);
        }
        Start::Spoiled(k) => {
            let ok = files.write(PATH, &k.bytes());
            let _ = rp_logln!(
                RunLog,
                "savings: off for this start: the last one ended within its first minutes with them on, kept {ok}"
            );
            shell.tell("Battery savings off");
        }
        Start::GivenUp => {
            let _ = rp_logln!(
                RunLog,
                "savings: off: two starts in a row ended early with them on"
            );
            shell.tell("Battery savings off");
        }
        Start::Asked => {
            let _ = rp_logln!(RunLog, "savings: off, {OFF_PATH} is on the card");
        }
    }
}
