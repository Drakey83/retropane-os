//! The 2700G's own memory asleep while the picture stands still (R659,
//! ADR-0031 amendment "2700G asleep").
//!
//! What the X51v showed (docs/hw/2700g.md "Windows Mobile at idle"):
//! Windows Mobile, still for ten seconds, has the chip's local SDRAM in
//! self-refresh, its clock off, and the system clock on the slow display
//! PLL; the loader, and RetroPane until now, leave all three running. The
//! picture stays up because it lies in the memory on the chip itself
//! ([`ON_DIE_END`]), which has its own power.
//!
//! While [`Asleep`] is held nothing may touch the local SDRAM (any address
//! from [`ON_DIE_END`] up) **or the display block's registers** (`0x2000`
//! up): Windows Mobile's Axim froze three times when a probe read those in
//! this state. So the bus is held by it, as `clock::Stopped` holds it.

use rp_hal_api::RegisterBus;

use crate::{Plane, clock, dark, layers, reg};

/// The local memory's clock: 1 on, 0 off.
pub const SDCLK: usize = 0x058;
/// The local memory's power: 0 active, 1 self-refresh.
pub const LMPWR: usize = 0x1008;
/// What the memory is doing, in [`LMPWR`]'s codes.
pub const LMPWRSTAT: usize = 0x100C;
/// Where the memory on the chip ends (the safe region, `rp-vram-map`).
pub const ON_DIE_END: usize = 0xB_0000;
/// The system clock's source while asleep: the display PLL.
const FROM_DISPLAY_PLL: u32 = 1;
/// CS3's and CS2's bus timing for a clock under 25 MHz (Dell's slowest
/// step; Windows Mobile's `MSC1`, idle): what `slow_bus` sets.
pub const SLOW_CS3: clock::Cs3 = (15, 13, 7);
/// See [`SLOW_CS3`].
pub const SLOW_CS2: u32 = 0x7FF1;
/// A plane's fetch enable (`GSCADR`, `VSCADR`, `HCCTRL` bit 31).
const FETCHES: u32 = 1 << 31;
/// The status polled this often, and this many times at most (1 ms).
const POLL_US: u32 = 5;
const POLLS: u32 = 200;
/// How long each try of a write is given before it is read back (ADR-0035
/// rule 4: read back, and written again up to three tries). The chip loses
/// writes made back to back on a slow clock (`clock.rs`, run G3), and the
/// way back starts on one. A write that lands costs only the first wait,
/// so waking stays short; the last is the 1 ms that cured G3.
const WRITE_WAITS_US: [u32; 3] = [5, 100, 1_000];

/// Why the memory was left awake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The picture, or part of it, lies in the memory to be put to sleep.
    Picture,
    /// The video plane or the cursor is being fetched.
    Overlay,
    /// The memory did not say it sleeps within a millisecond. It was left
    /// awake.
    Status(Stuck),
}

/// The memory asleep; the only way to the chip is [`Asleep::wake`] and
/// [`Asleep::stop_cores`].
#[must_use = "the memory stays asleep until `wake`"]
pub struct Asleep<'a, B: RegisterBus> {
    bus: &'a mut B,
    source: u32,
    sdclk: u32,
    /// Microseconds until the memory said it slept.
    pub took: Took,
}

/// The memory's registers when it did not do as asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stuck {
    /// [`LMPWRSTAT`] as read last.
    pub status: u32,
    /// [`LMPWR`] as read last: not what was written, the write was lost.
    pub asked: u32,
}

/// One way done: how long the memory took to say so, and the writes the
/// chip lost on the way (each written again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Took {
    /// Microseconds until the status said it.
    pub us: u32,
    /// Writes that read back wrong and were made again.
    pub rewrites: u32,
}

/// `value` written until it reads back; the writes lost before that.
pub(crate) fn hold<B: RegisterBus>(
    bus: &mut B,
    reg: usize,
    value: u32,
    delay_us: &mut impl FnMut(u32),
) -> u32 {
    for (lost, wait) in (0..).zip(WRITE_WAITS_US) {
        bus.write32(reg, value);
        delay_us(wait);
        if bus.read32(reg) == value {
            return lost;
        }
    }
    WRITE_WAITS_US.len() as u32
}

fn wait_status<B: RegisterBus>(
    bus: &mut B,
    want: u32,
    delay_us: &mut impl FnMut(u32),
) -> Result<u32, Stuck> {
    for n in 0..POLLS {
        if bus.read32(LMPWRSTAT) & 3 == want {
            return Ok(n * POLL_US);
        }
        delay_us(POLL_US);
    }
    Err(Stuck {
        status: bus.read32(LMPWRSTAT),
        asked: bus.read32(LMPWR),
    })
}

/// Puts the local memory to sleep, in the order the X51v is known to take:
/// self-refresh, its clock off, the processor's bus slowed (`slow_bus`:
/// CS3's timing for a clock under 25 MHz), the system clock to the display
/// PLL. The 2D engine and the 3D core must be idle.
///
/// `touch` reads the local memory (any word from [`ON_DIE_END`] up), first of
/// all. In two X51v runs (power-0001 and power-normal-0001, 2026-12-25) the
/// memory slept after the CPU had used it, and but for one nap a run it
/// refused when it had not been used since it woke: a suspected cause, which
/// the next run's control tries settle. Dell's driver reads the status and
/// goes on whatever it says.
///
/// # Errors
/// [`Refused`], with everything as found.
pub fn sleep<'a, B: RegisterBus>(
    bus: &'a mut B,
    vram_size: usize,
    touch: impl FnOnce(),
    slow_bus: impl FnOnce(),
    delay_us: impl FnMut(u32),
) -> Result<Asleep<'a, B>, Refused> {
    let picture = Plane::decode(
        bus.read32(reg::GSCTRL),
        bus.read32(reg::GSCADR),
        bus.read32(reg::GSADR),
        vram_size,
    )
    .ok_or(Refused::Picture)?;
    if picture.offset + picture.stride * usize::from(picture.height) > ON_DIE_END {
        return Err(Refused::Picture);
    }
    if (bus.read32(layers::reg::VSCADR) | bus.read32(layers::reg::HCCTRL)) & FETCHES != 0 {
        return Err(Refused::Overlay);
    }
    down(bus, touch, slow_bus, delay_us)
}

/// [`sleep`] with nothing shown: the memory on the chip napping, `_dark` its
/// proof, says no plane is fetched from anywhere.
///
/// # Errors
/// [`Refused::Status`], with everything as found.
pub fn sleep_dark<'a, B: RegisterBus>(
    bus: &'a mut B,
    _dark: &dark::Nap,
    touch: impl FnOnce(),
    slow_bus: impl FnOnce(),
    delay_us: impl FnMut(u32),
) -> Result<Asleep<'a, B>, Refused> {
    down(bus, touch, slow_bus, delay_us)
}

fn down<'a, B: RegisterBus>(
    bus: &'a mut B,
    touch: impl FnOnce(),
    slow_bus: impl FnOnce(),
    mut delay_us: impl FnMut(u32),
) -> Result<Asleep<'a, B>, Refused> {
    let (source, sdclk) = (bus.read32(clock::SYSCLKSRC), bus.read32(SDCLK));
    touch();
    let mut rewrites = hold(bus, LMPWR, 1, &mut delay_us);
    let us = match wait_status(bus, 1, &mut delay_us) {
        Ok(us) => us,
        Err(seen) => {
            hold(bus, LMPWR, 0, &mut delay_us);
            let _ = wait_status(bus, 0, &mut delay_us);
            return Err(Refused::Status(seen));
        }
    };
    rewrites += hold(bus, SDCLK, 0, &mut delay_us);
    slow_bus();
    rewrites += hold(bus, clock::SYSCLKSRC, FROM_DISPLAY_PLL, &mut delay_us);
    Ok(Asleep {
        bus,
        source,
        sdclk,
        took: Took { us, rewrites },
    })
}

impl<B: RegisterBus> Asleep<'_, B> {
    /// The 2D and 3D cores' clocks stopped too, until the returned guard
    /// is dropped.
    pub fn stop_cores(&mut self) -> clock::Stopped<'_, B> {
        clock::stop_whole(self.bus)
    }

    /// The core PLL off for this sleep ([`clock::pll_off`]).
    pub fn pll_off(&mut self, delay_us: impl FnMut(u32)) -> Option<(u32, u32)> {
        clock::pll_off(self.bus, delay_us)
    }

    /// The core PLL locked again at `pll`, before [`Self::wake`]. `None`: it
    /// never locked, and the wake leaves the system clock on the display's
    /// PLL, slow but running; the processor's bus has to stay slow with it.
    pub fn pll_on(&mut self, pll: u32, delay_us: impl FnMut(u32)) -> Option<u32> {
        let us = clock::pll_on(self.bus, pll, delay_us);
        if us.is_none() {
            self.source = FROM_DISPLAY_PLL;
        }
        us
    }

    /// The memory awake again, the way back: its clock, out of
    /// self-refresh, the system clock's source as found, then the
    /// processor's bus as it was (`fast_bus`). The microseconds until the
    /// memory said it was active, or what its status read if it never did.
    pub fn wake(
        self,
        fast_bus: impl FnOnce(),
        mut delay_us: impl FnMut(u32),
    ) -> Result<Took, Stuck> {
        let mut rewrites = hold(self.bus, SDCLK, self.sdclk, &mut delay_us);
        rewrites += hold(self.bus, LMPWR, 0, &mut delay_us);
        let us = wait_status(self.bus, 0, &mut delay_us);
        rewrites += hold(self.bus, clock::SYSCLKSRC, self.source, &mut delay_us);
        fast_bus();
        us.map(|us| Took { us, rewrites })
    }
}

/// The way back for a program that crashed or was stopped with the memory
/// asleep, where no [`Asleep`] can be had: the cores' clocks (`mbxclk`) and
/// the memory's on, the memory out of self-refresh, the system clock on
/// `source`; then `fast_bus`. Before anything else touches the chip: the
/// crash screen reads the display block, which is what must not be read
/// asleep.
pub fn rescue<B: RegisterBus>(
    bus: &mut B,
    source: u32,
    mbxclk: u32,
    fast_bus: impl FnOnce(),
    mut delay_us: impl FnMut(u32),
) {
    let _ = clock::restore(bus, mbxclk);
    hold(bus, SDCLK, 1, &mut delay_us);
    hold(bus, LMPWR, 0, &mut delay_us);
    let _ = wait_status(bus, 0, &mut delay_us);
    hold(bus, clock::SYSCLKSRC, source, &mut delay_us);
    fast_bus();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    /// The X51v as the loader leaves it, the picture at `offset`.
    fn awake(offset: usize) -> MockBus {
        let mut bus = MockBus::new();
        let mut p = Plane::fullscreen(&crate::X51V_VGA, crate::PixelFormat::Rgb565);
        p.offset = offset;
        crate::graphics_set(&mut bus, &p, layers::Layer::SOLO, false);
        bus.preset(clock::SYSCLKSRC, 2);
        bus.preset(SDCLK, 1);
        bus
    }

    fn seen(bus: &MockBus) -> Vec<(usize, u32)> {
        bus.writes()
            .iter()
            .copied()
            .filter(|w| [LMPWR, SDCLK, clock::SYSCLKSRC].contains(&w.0))
            .collect()
    }

    #[test]
    fn asleep_and_awake_in_order() {
        let mut bus = awake(0);
        bus.preset(LMPWRSTAT, 1);
        let (mut touched, mut slowed) = (false, false);
        let a = sleep(
            &mut bus,
            16 << 20,
            || touched = true,
            || slowed = true,
            |_| {},
        )
        .ok()
        .unwrap();
        assert!(touched && slowed);
        // the status is still 1 in the mock: the wake says so, and still
        // puts the clock back
        let mut fast = false;
        let stuck = Stuck {
            status: 1,
            asked: 0,
        };
        assert_eq!(a.wake(|| fast = true, |_| {}), Err(stuck));
        assert!(fast);
        assert_eq!(
            seen(&bus),
            [
                (LMPWR, 1),
                (SDCLK, 0),
                (clock::SYSCLKSRC, 1),
                (SDCLK, 1),
                (LMPWR, 0),
                (clock::SYSCLKSRC, 2),
            ]
        );
    }

    #[test]
    fn a_picture_past_the_chip_keeps_it_awake() {
        // the loader's own place: 0x60000 + 600 KiB ends at 0xF6000
        for at in [0x6_0000, 0x1_A010, 0x29_6000] {
            let mut bus = awake(at);
            let r = sleep(
                &mut bus,
                16 << 20,
                || panic!("touched"),
                || panic!("slowed"),
                |_| {},
            );
            assert_eq!(r.err(), Some(Refused::Picture), "{at:#x}");
            assert!(seen(&bus).is_empty());
        }
    }

    #[test]
    fn a_plane_being_fetched_keeps_it_awake() {
        for r in [layers::reg::VSCADR, layers::reg::HCCTRL] {
            let mut bus = awake(0);
            bus.preset(r, FETCHES);
            let got = sleep(
                &mut bus,
                16 << 20,
                || panic!("touched"),
                || panic!("slowed"),
                |_| {},
            );
            assert_eq!(got.err(), Some(Refused::Overlay));
            assert!(seen(&bus).is_empty());
        }
    }

    #[test]
    fn a_memory_that_never_sleeps_is_left_active() {
        let mut bus = awake(0);
        let got = sleep(&mut bus, 16 << 20, || {}, || panic!("slowed"), |_| {});
        assert_eq!(
            got.err(),
            Some(Refused::Status(Stuck {
                status: 0,
                asked: 1
            }))
        );
        assert_eq!(seen(&bus), [(LMPWR, 1), (LMPWR, 0)]);
    }

    /// A write the chip lost is seen and made again (ADR-0035 rule 4).
    #[test]
    fn a_lost_write_is_made_again() {
        let mut bus = awake(0);
        bus.preset(LMPWRSTAT, 1);
        bus.script_reads(LMPWR, &[0]);
        let mut waited = 0;
        let a = sleep(&mut bus, 16 << 20, || {}, || {}, |us| waited += us)
            .ok()
            .unwrap();
        assert_eq!(a.took, Took { us: 0, rewrites: 1 });
        // two for the lost one, one each for the clock and its source
        assert_eq!(waited, 5 + 100 + 5 + 5);
        drop(a);
        assert_eq!(seen(&bus)[..3], [(LMPWR, 1), (LMPWR, 1), (SDCLK, 0)]);
    }

    #[test]
    fn a_crash_asleep_is_brought_back_without_the_display_block() {
        let mut bus = MockBus::new();
        let mut fast = false;
        rescue(&mut bus, 2, 5, || fast = true, |_| {});
        assert!(fast);
        assert_eq!(
            bus.writes(),
            [
                (clock::MBXCLK, 5),
                (SDCLK, 1),
                (LMPWR, 0),
                (clock::SYSCLKSRC, 2),
            ]
        );
    }
}
