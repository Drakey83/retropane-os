//! The 2700G with nothing to show (R1400, ADR-0031's amendment "Screen
//! off"): its plane no longer fetched and the frame memory on the chip
//! asleep, on top of the local memory's own sleep ([`crate::memsleep`]).
//!
//! Rule 0: Windows Mobile shuts both memories down (`ODFBPWR` 3, `LMPWR` 3),
//! forgets every picture and pays for it at the next touch. Ours asks for the
//! sleep that keeps them (`ODFBPWR` 2, which his own clock change uses with
//! the picture there after it), so there is nothing to draw again, and takes
//! it only while the loop itself sleeps: a frame drawn behind the dark
//! screen can never meet a memory that is asleep. What his deeper level would
//! save over it is for the X51v to say.
//!
//! **Not to be relied on yet:** on 2026-10-20 this memory slept and did not
//! wake, with the display already broken by a clock test (docs/hw/2700g.md).
//! So its answer is read, never taken for granted, and only a test build whose
//! last step this is may use it. On 2026-12-27 it slept in the whole OS and did
//! not say it woke either: its writes were the only ones of the way back not
//! read back, on a chip that loses writes after a slow clock, and it came
//! straight after the system clock's change, where Dell's driver waits 250 us
//! (docs/hw/2700g.md). Both are seen to now, and a failure says what the
//! register holds.

use rp_hal_api::RegisterBus;

use crate::memsleep::{Stuck, hold};
use crate::{layers, reg};

/// The power of the frame memory on the chip: bits 1-0 the mode (0 active,
/// 2 asleep, 3 shut down).
pub const ODFBPWR: usize = 0x064;
/// What it is doing: bit 2 active, bit 1 asleep, bit 0 shut down.
pub const ODFBSTAT: usize = 0x068;
const SLEEP: u32 = 2;
const SAYS_ASLEEP: u32 = 1 << 1;
const SAYS_ACTIVE: u32 = 1 << 2;
/// A plane's fetch enable.
const FETCH: u32 = 1 << 31;
/// Longer than a refresh: the last fetch is over.
const REFRESH_US: u32 = 20_000;
/// The system clock steady after its change, before this memory is woken.
const CLOCK_US: u32 = 250;
const POLL_US: u32 = 10;
/// 5 ms at most for the memory to say what it does.
const POLLS: u32 = 500;

/// How the memory was found to be awake again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Woke {
    /// Writes that were lost and made again.
    pub lost: u32,
    /// The status said it only once the picture was fetched from it.
    pub fetched: bool,
}

/// Why nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The picture, a film's plane or the cursor is being fetched.
    Shown,
    /// The memory was not active to begin with, or did not say it sleeps
    /// (its status); it was asked awake again.
    Status(u32),
}

/// The memory on the chip asleep. Nothing may read or write it (below
/// `memsleep::ON_DIE_END`) until [`Nap::wake`].
#[derive(Debug, PartialEq, Eq)]
#[must_use = "the memory stays asleep until `wake`"]
pub struct Nap {
    power: u32,
}

fn fetched<B: RegisterBus>(bus: &mut B) -> bool {
    let planes = [reg::GSCADR, layers::reg::VSCADR, layers::reg::HCCTRL];
    planes.into_iter().any(|r| bus.read32(r) & FETCH != 0)
}

fn says<B: RegisterBus>(bus: &mut B, bit: u32, delay_us: &mut impl FnMut(u32)) -> Result<(), u32> {
    for _ in 0..POLLS {
        if bus.read32(ODFBSTAT) & bit != 0 {
            return Ok(());
        }
        delay_us(POLL_US);
    }
    Err(bus.read32(ODFBSTAT))
}

/// The picture no longer fetched; the memory keeps it and may be drawn into.
/// The panel must be dark already. A frame shown since brings the fetch back,
/// so this is asked before every nap and costs nothing where it holds.
pub fn hide<B: RegisterBus>(bus: &mut B, mut delay_us: impl FnMut(u32)) {
    let plane = bus.read32(reg::GSCADR);
    if plane & FETCH != 0 {
        bus.write32(reg::GSCADR, plane & !FETCH);
        delay_us(REFRESH_US);
    }
}

/// The picture fetched again, before the panel comes up.
pub fn show<B: RegisterBus>(bus: &mut B) {
    let plane = bus.read32(reg::GSCADR);
    if plane & FETCH == 0 {
        bus.write32(reg::GSCADR, plane | FETCH);
    }
}

/// The memory on the chip put to sleep, after [`hide`].
///
/// # Errors
/// [`Refused`], with the memory as found.
///
/// `known`: a wake before this one was seen by a fetch ([`Woke::fetched`]), so
/// a status still at asleep is only an old one.
pub fn nap<B: RegisterBus>(
    bus: &mut B,
    known: bool,
    mut delay_us: impl FnMut(u32),
) -> Result<Nap, Refused> {
    if fetched(bus) {
        return Err(Refused::Shown);
    }
    let seen = bus.read32(ODFBSTAT);
    if seen & SAYS_ACTIVE == 0 && !known {
        return Err(Refused::Status(seen));
    }
    let nap = Nap {
        power: bus.read32(ODFBPWR),
    };
    hold(bus, ODFBPWR, SLEEP, &mut delay_us);
    if let Err(seen) = says(bus, SAYS_ASLEEP, &mut delay_us) {
        let _ = nap.wake(bus, known, delay_us);
        return Err(Refused::Status(seen));
    }
    Ok(nap)
}

impl Nap {
    /// The memory awake, its answer awaited.
    ///
    /// Where the status does not move by itself the picture is fetched for a
    /// moment, the panel still dark: each time it stayed at asleep (2026-10-20,
    /// 2026-12-27 and 28) nothing was being fetched, and the picture was right
    /// once it was again. Seen so once, the status is `known` to lag and is
    /// not waited for: the write read back and the clock's wait stand for it,
    /// as in Dell's driver, which never reads it.
    ///
    /// # Errors
    /// The status, if it did not say it is active, and what the register
    /// holds: as written, or the write never took.
    pub fn wake<B: RegisterBus>(
        self,
        bus: &mut B,
        known: bool,
        mut delay_us: impl FnMut(u32),
    ) -> Result<Woke, Stuck> {
        delay_us(CLOCK_US);
        let lost = hold(bus, ODFBPWR, self.power, &mut delay_us);
        let woke = |fetched| Ok(Woke { lost, fetched });
        if known && bus.read32(ODFBPWR) == self.power {
            delay_us(CLOCK_US);
            return woke(true);
        }
        if says(bus, SAYS_ACTIVE, &mut delay_us).is_ok() {
            return woke(false);
        }
        show(bus);
        delay_us(REFRESH_US);
        let said = says(bus, SAYS_ACTIVE, &mut delay_us);
        hide(bus, &mut delay_us);
        match said {
            Ok(()) => woke(true),
            Err(status) => Err(Stuck {
                status,
                asked: bus.read32(ODFBPWR),
            }),
        }
    }
}

/// For a crash, where no [`Nap`] can be had: the memory active and the
/// picture fetched, whatever was found. The local memory must be awake.
pub fn rescue<B: RegisterBus>(bus: &mut B, mut delay_us: impl FnMut(u32)) {
    if bus.read32(ODFBSTAT) & SAYS_ACTIVE == 0 {
        hold(bus, ODFBPWR, 0, &mut delay_us);
        let _ = says(bus, SAYS_ACTIVE, &mut delay_us);
    }
    show(bus);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    fn shown(status: u32) -> MockBus {
        let mut bus = MockBus::new();
        bus.preset(reg::GSCADR, FETCH | 5);
        bus.preset(ODFBSTAT, status);
        bus
    }

    #[test]
    fn the_fetch_ends_before_the_memory_sleeps_and_begins_after_it_wakes() {
        // (a status that says both, as the mock's stands still)
        let mut bus = shown(SAYS_ACTIVE | SAYS_ASLEEP);
        let mut waited = 0;
        assert_eq!(nap(&mut bus, false, |_| {}), Err(Refused::Shown));
        hide(&mut bus, |us| waited += us);
        assert!(waited >= 17_000, "a refresh: {waited}");
        // a second nap with nothing drawn since waits for nothing
        for _ in 0..2 {
            hide(&mut bus, |_| panic!("waited"));
            let n = nap(&mut bus, false, |_| {}).unwrap();
            assert_eq!(
                n.wake(&mut bus, false, |_| {}),
                Ok(Woke {
                    lost: 0,
                    fetched: false
                })
            );
        }
        show(&mut bus);
        assert_eq!(
            bus.writes(),
            [
                (reg::GSCADR, 5),
                (ODFBPWR, 2),
                (ODFBPWR, 0),
                (ODFBPWR, 2),
                (ODFBPWR, 0),
                (reg::GSCADR, FETCH | 5)
            ]
        );
    }

    #[test]
    fn a_memory_that_will_not_sleep_is_put_back() {
        let mut bus = shown(SAYS_ACTIVE);
        hide(&mut bus, |_| {});
        assert_eq!(
            nap(&mut bus, false, |_| {}),
            Err(Refused::Status(SAYS_ACTIVE))
        );
        assert_eq!(bus.value(ODFBPWR), 0);
    }

    #[test]
    fn one_that_never_wakes_is_said_and_a_crash_still_shows_the_picture() {
        let mut bus = shown(SAYS_ASLEEP);
        hide(&mut bus, |_| {});
        assert_eq!(
            nap(&mut bus, false, |_| {}),
            Err(Refused::Status(SAYS_ASLEEP))
        );
        assert_eq!(
            Nap { power: 0 }.wake(&mut bus, false, |_| {}),
            Err(Stuck {
                status: SAYS_ASLEEP,
                asked: 0
            })
        );
        rescue(&mut bus, |_| {});
        assert_eq!(bus.value(ODFBPWR), 0);
        assert_eq!(bus.value(reg::GSCADR), FETCH | 5);
    }

    #[test]
    fn a_film_s_plane_keeps_it_awake() {
        let mut bus = shown(SAYS_ACTIVE);
        hide(&mut bus, |_| {});
        bus.preset(layers::reg::VSCADR, FETCH);
        assert_eq!(nap(&mut bus, false, |_| {}), Err(Refused::Shown));
        assert_eq!(bus.value(ODFBPWR), 0);
    }

    #[test]
    fn once_a_fetch_has_shown_it_awake_its_old_status_is_not_waited_for() {
        let mut bus = shown(SAYS_ASLEEP);
        hide(&mut bus, |_| {});
        let n = nap(&mut bus, true, |_| {}).unwrap();
        assert_eq!(bus.value(ODFBPWR), 2);
        let mut waited = 0;
        let woke = n.wake(&mut bus, true, |us| waited += us);
        assert_eq!(
            woke,
            Ok(Woke {
                lost: 0,
                fetched: true
            })
        );
        assert!((2 * CLOCK_US..1_000).contains(&waited), "{waited}");
        assert_eq!(bus.value(ODFBPWR), 0);
        assert_eq!(bus.value(reg::GSCADR), 5, "nothing fetched meanwhile");
    }
}
