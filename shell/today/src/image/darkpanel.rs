//! The panel's supplies off whenever its light is out (R1400, ADR-0031's
//! amendment "Screen off"): how and in what order is
//! `rp_hal_x51v::panel`'s, when is here. In a kit once its start has
//! allowed it (`rp_hal_x51v::savings`); the measuring run ([`draws`]) has it
//! for its own states.
//!
//! Rule 0: Windows Mobile takes them off by a timer, 60 s and more after the
//! last touch, inside one call that waits 80 ms, and draws everything again
//! after. Ours follows the light itself: with it out nothing can be read, so
//! the panel goes at once, the loop sleeps through the waits, and the picture
//! is kept.
//!
//! What fails: a board not as the order expects leaves the panel on and says
//! so once; a crash brings picture and supplies back before a word is drawn
//! ([`rescue`]); a hang ends in the watchdog's reset, whose start sets them.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_mbx_display::dark as fetch;
use rp_hal_x51v::{panel, savings};

/// Asked for by its own switch, whatever the card says of the last start.
const FORCED: bool = option_env!("RP_PANEL_OFF").is_some();
/// Built for the measuring run, a kit, or by itself.
pub(super) const ON: bool = draws::ON || eightcolors::ON || savings::built(savings::PANEL, FORCED);

/// The panel, once found as Dell's order expects it.
static PANEL: rt::Global<Option<panel::Panel>> = rt::Global::new(None);
/// Whether the shell wants no light at all ([`light`]).
static UNLIT: rt::Global<bool> = rt::Global::new(false);

/// The way out and back as it was asked: since when, and, once asked back,
/// whether that met it all the way out.
static ASKED: rt::Global<(Option<u32>, Option<bool>)> = rt::Global::new((None, None));

/// Notes what is asked of the panel, and says a return once it is lit.
fn note(off: bool, dark: bool, lit: bool, now: u32) {
    let over = ASKED.with(|(from, met)| {
        if off {
            from.get_or_insert(now);
            *met = None;
            return None;
        }
        let whole = *met.get_or_insert(dark);
        if !lit {
            return None;
        }
        *met = None;
        from.take().map(|t| (now.wrapping_sub(t), whole))
    });
    if let Some((ms, whole)) = over {
        let how = if whole { "" } else { ", asked on its way out" };
        let _ = rp_logln!(RunLog, "panel: back after {ms} ms{how}");
    }
}

/// The board as the panel's order drives it.
struct Wires<'a, B, S> {
    gpio: &'a mut rp_drv_pxa_gpio::Gpio<rp_hal_pxa27x::Mmio>,
    cpld: &'a mut rp_drv_cpld::Cpld<B, S>,
}

impl<B: rp_hal_api::RegisterBus16, S: rp_drv_cpld::Shadow> panel::Board for Wires<'_, B, S> {
    fn cpld(&mut self, reg: usize, bit: u16, on: bool) {
        if on {
            self.cpld.set(reg, bit);
        } else {
            self.cpld.clear(reg, bit);
        }
    }
    fn pin(&mut self, pin: u8, high: bool) {
        self.gpio.write(pin, high);
    }
    fn edge(&mut self) {
        rt::delay_us(1);
    }
}

/// Whether every supply is off.
pub(super) fn dark() -> bool {
    ON && PANEL.with(|p| p.as_ref().is_some_and(panel::Panel::dark))
}

/// The light's counts for `want`: none until the panel is up again.
pub(super) fn light(want: u32) -> u32 {
    if !ON {
        return want;
    }
    UNLIT.with(|u| *u = want == 0);
    if PANEL.with(|p| p.as_ref().is_some_and(|p| !p.lit())) {
        0
    } else {
        want
    }
}

/// Whether the panel is known, looked for the first time it is asked: a board
/// not as Dell's order expects is said once and left alone.
fn found<B: rp_hal_api::RegisterBus16, S: rp_drv_cpld::Shadow>(
    gpio: &mut rp_drv_pxa_gpio::Gpio<rp_hal_pxa27x::Mmio>,
    cpld: &mut rp_drv_cpld::Cpld<B, S>,
) -> bool {
    if PANEL.with(|p| p.is_none()) {
        struct Wait;
        impl rp_drv_cpld::Delay for Wait {
            fn delay_us(&mut self, us: u32) {
                rt::delay_us(us);
            }
        }
        let found = panel::Found {
            supplies: cpld.shadow(panel::SUPPLIES),
            more: cpld.shadow(panel::MORE),
            pins_plain: panel::PINS
                .iter()
                .all(|&p| gpio.is_output(p) && gpio.function(p) == 0),
            sharp: cpld.panel(&mut Wait) == rp_drv_cpld::Panel::Sharp37Vga,
        };
        let is = panel::Panel::found(found);
        if is.is_none() {
            static SAID: rt::Global<bool> = rt::Global::new(false);
            if !SAID.with(|s| core::mem::replace(s, true)) {
                let _ = rp_logln!(RunLog, "panel: BAD left on: {found:?}");
            }
            return false;
        }
        PANEL.with(|p| *p = is);
    }
    true
}

/// One word to the panel's timing chip ([`panel::Panel::try_word`]).
pub(super) fn try_word(
    gpio: &rp_audio_x51v::SharedGpio,
    cpld: &mut rp_audio_x51v::BoardCpld,
    reg: u8,
    value: u8,
) -> bool {
    let mut gpio = gpio.borrow_mut();
    if !eightcolors::ON || !found(&mut gpio, cpld) {
        return false;
    }
    let mut wires = Wires {
        gpio: &mut gpio,
        cpld,
    };
    PANEL.with(|p| {
        p.as_ref()
            .is_some_and(|p| p.try_word(reg, value, &mut wires))
    })
}

/// The standby face in the panel's 8 colors (R136, ADR-0031's "8 colors":
/// about 2.6 mA less on the X51v, 2026-12-30). Once a pass, before a new frame
/// is drawn. `up`: the face's own frame is on the screen, so no page made for
/// every color is ever shown in 8; `whole`: the picture isn't darkened to
/// below half, where white would be black.
///
/// Rule 0: Dell's drivers never use the mode; it needed the word found first.
///
/// What fails: a crash and the panel's way off send every color first
/// ([`panel::Panel`]); a hang ends in the watchdog's reset, and the first pass
/// of every start sends it too.
pub(super) fn colors(
    shell: &mut rp_shell::Shell,
    gpio: &rp_audio_x51v::SharedGpio,
    cpld: Option<&mut rp_audio_x51v::BoardCpld>,
    up: bool,
    whole: bool,
) {
    if !savings::built(savings::PANEL, FORCED) || draws::ON || eightcolors::ON {
        return;
    }
    let may = savings::on(savings::PANEL, FORCED) && whole && !LEFT.with(|l| *l);
    let dark = UNLIT.with(|u| *u);
    let is = PANEL.with(|p| p.as_ref().map(panel::Panel::eight));
    // (once in, a new minute's frame doesn't take it out)
    let eight = may && !dark && shell.on_standby() && (up || is == Some(true));
    let same = is == Some(eight);
    static TOLD: rt::Global<bool> = rt::Global::new(false);
    if same && TOLD.with(|t| *t) {
        shell.set_eight(may);
        return;
    }
    let Some(cpld) = cpld else { return };
    /// Looks at a board not as expected: a few, then none each pass.
    static LOOKS: rt::Global<u8> = rt::Global::new(3);
    let mut gpio = gpio.borrow_mut();
    if is.is_none() && LOOKS.with(|l| *l == 0) {
        return;
    }
    if !found(&mut gpio, cpld) {
        LOOKS.with(|l| *l -= 1);
        return;
    }
    shell.set_eight(may);
    let mut wires = Wires {
        gpio: &mut gpio,
        cpld,
    };
    let sent = PANEL.with(|p| p.as_mut().is_some_and(|p| p.colors(eight, &mut wires)));
    if sent && TOLD.with(|t| core::mem::replace(t, true)) {
        let _ = rp_logln!(
            RunLog,
            "panel: {}",
            if eight { "8 colors" } else { "every color" }
        );
    }
}

/// The OS is on its way out: no 8 colors from here on.
static LEFT: rt::Global<bool> = rt::Global::new(false);

/// The panel lit and in every color before the loader or a restart: it keeps
/// both over them, and what comes next can neither know nor mend it. The light
/// is still out where the panel was, and comes after. A run that ended with
/// the screen off left the loader's page, and the next start's, on a panel
/// with no supplies (the X51v, 2026-12-31).
pub(super) fn leave(
    regs: &mut impl rp_hal_api::RegisterBus,
    gpio: &rp_audio_x51v::SharedGpio,
    cpld: Option<&mut rp_audio_x51v::BoardCpld>,
) {
    LEFT.with(|l| *l = true);
    if let Some(cpld) = cpld {
        let mut gpio = gpio.borrow_mut();
        let mut wires = Wires {
            gpio: &mut gpio,
            cpld,
        };
        PANEL.with(|p| {
            if let Some(p) = p.as_mut().filter(|p| p.eight() || !p.lit()) {
                if !p.lit() {
                    fetch::show(regs);
                    let _ = rp_logln!(RunLog, "panel: brought up for what comes next");
                }
                p.rescue(&mut wires, |ms| rt::delay_us(ms * 1_000));
            }
        });
    }
}

/// The panel's next step, once a pass after the light's (`light_off`: its
/// duty is 0). The ms until the next is due, for the loop to sleep to.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn step(
    regs: &mut impl rp_hal_api::RegisterBus,
    gpio: &rp_audio_x51v::SharedGpio,
    cpld: Option<&mut rp_audio_x51v::BoardCpld>,
    light_off: bool,
    now_ms: u64,
) -> Option<u32> {
    if !ON {
        return None;
    }
    let off = draws::panel_off()
        .or_else(eightcolors::panel_off)
        .unwrap_or_else(|| savings::on(savings::PANEL, FORCED) && UNLIT.with(|u| *u));
    let up = PANEL.with(|p| p.as_ref().is_none_or(panel::Panel::lit));
    if !off && up {
        return None;
    }
    let cpld = cpld?;
    let mut gpio = gpio.borrow_mut();
    if !found(&mut gpio, cpld) {
        return None;
    }
    if off && !light_off {
        // (the light first: the next pass sees it out)
        return Some(1);
    }
    if !off {
        // the picture back before there is a panel to show it
        fetch::show(regs);
    }
    let mut wires = Wires {
        gpio: &mut gpio,
        cpld,
    };
    PANEL.with(|p| {
        let p = p.as_mut()?;
        let dark = p.dark();
        let next = p.step(off, now_ms as u32, &mut wires);
        note(off, dark, p.lit(), now_ms as u32);
        // (up again: the light's own pass comes at once)
        next.or((!off && p.lit()).then_some(1))
    })
}

/// On a crash, the 2700G awake: the picture and the panel's supplies back, so
/// that what it says can be read.
pub(super) fn rescue() {
    if !ON {
        return;
    }
    let Some(mut p) = PANEL
        .with(core::mem::take)
        .filter(|p| !p.lit() || p.eight())
    else {
        return;
    };
    if !p.lit()
        && let Some((mut regs, _)) = rp_hal_x51v::devices::emergency_mbx()
    {
        fetch::rescue(&mut regs, rt::delay_us);
    }
    if let Some(g) = rt::emergency_gpio()
        && let Some((bus, table)) = rp_hal_x51v::devices::emergency_cpld()
    {
        let mut gpio = rp_drv_pxa_gpio::Gpio::new(g);
        let mut cpld = rp_drv_cpld::Cpld::adopt(bus, table).0;
        let mut wires = Wires {
            gpio: &mut gpio,
            cpld: &mut cpld,
        };
        p.rescue(&mut wires, |ms| rt::delay_us(ms * 1_000));
    }
}
