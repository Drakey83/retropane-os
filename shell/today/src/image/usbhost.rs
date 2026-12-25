//! USB keyboards, mice and controllers in the shell (ADR-0033 R4), in an
//! image built with `RP_TODAY_USB_HOST` only.
//!
//! A normal image has none of this: the USB connector stays the PC's, and
//! the host controller stays in reset. Not until the owner has seen the
//! connector change hands on the X51v once, with nothing on it that could
//! be hurt (docs/hw/uhc.md, "What the X51v must show").

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_devdb::usb;
use rp_drv_pxa_uhc::port::{self, Answer, Link, Role, Side};
use rp_drv_pxa_uhc::{Memory, Uhc, room};
use rp_hal_pxa27x::Mmio;
use rp_hal_pxa27x::rt::IrqLine;
use rp_hal_pxa27x::shared::SharedWords;
use rp_hid::keymap::KeyMap;
use rp_usbhost::{Book, Event, Host};

/// Whether this image takes the USB connector for keyboards and mice.
pub(super) const USB_HOST: bool = option_env!("RP_TODAY_USB_HOST").is_some();

/// The connector's root port: it shares the device controller's transceiver
/// (docs/hw/udc.md T4).
const PORT: usize = 2;
/// The room's start: what `HcHCCA` can name.
const ALIGN: usize = 256;

/// The pool words it needs: the room, its alignment, and the state beside
/// it (~14 KB); none in a normal image.
pub(super) const USB_WORDS: usize = if USB_HOST {
    room::SIZE / 4 + ALIGN / 4 + core::mem::size_of::<UsbIn>().div_ceil(4) + 8
} else {
    0
};

struct Room(SharedWords);

impl Memory for Room {
    fn bus(&self) -> u32 {
        self.0.bus()
    }
    fn read(&mut self, at: usize, out: &mut [u32]) {
        self.0.read(at / 4, out);
    }
    fn write(&mut self, at: usize, words: &[u32]) {
        self.0.write(at / 4, words);
    }
}

pub(super) struct UsbIn {
    host: Host<Mmio, Room>,
    udc: Mmio,
    irq: IrqLine,
    role: Role,
    /// The pointer on its plane ([`bt_pointer`]'s two).
    arrow: Option<u32>,
    shown: bool,
    /// When a failed controller is started again.
    again_ms: Option<u32>,
}

/// Makes it in `words` and takes the connector. The loop's thread keeps it
/// ([`Loop::usb`]): it holds register windows, which have one owner.
#[inline(never)]
#[optimize(size)]
pub(super) fn usb_host_start(words: &'static mut [u32], now_ms: u32) -> Option<&'static mut UsbIn> {
    let (room_words, state) = words.split_at_mut_checked(room::SIZE / 4 + ALIGN / 4)?;
    let (Some(ram), Some((slot, _))) = (
        SharedWords::new(room_words, room::SIZE / 4, ALIGN),
        rp_hal_mem::uninit_in::<UsbIn>(rp_hal_mem::words_as_bytes_mut(state)),
    ) else {
        let _ = rp_logln!(RunLog, "usb host: no room");
        return None;
    };
    let (Some(udc), Some(uhc), Some(irq)) = (
        rt::take_udc(),
        rt::take_uhc(),
        rt::take_irq(rp_hal_pxa27x::soc::irq::USB_HOST),
    ) else {
        let _ = rp_logln!(RunLog, "usb host: the controllers are taken");
        return None;
    };
    let u = rp_hal_mem::in_place!(slot, UsbIn {
        host: @with |s| Host::make(s, Uhc::new(uhc, Room(ram), PORT)),
        udc: udc,
        irq: irq,
        role: Role::new(USB_HOST),
        arrow: None,
        shown: false,
        again_ms: None,
    });
    // (nothing of this image uses the PC's link: `NET` is off with it)
    if u.role.ask(Side::Host, Link::Idle, false) == Answer::Switch {
        usb_take(u, now_ms);
    }
    Some(u)
}

/// A device gone lets go of the mouse button it held: the shell is told, or
/// it would hold the press for good.
fn usb_let_go(shell: &mut Shell, e: Event) {
    if let Event::Action(a) = e {
        let _ = bt_action(shell, a);
    }
}

/// The connector to the host controller.
fn usb_take(u: &mut UsbIn, now_ms: u32) {
    let up = u.host.start(now_ms, &mut rt::delay_us);
    if up {
        port::to_host(&mut u.udc);
        u.role.switched(Side::Host);
        u.host.controller().set_interrupts(true);
    }
    let _ = rp_logln!(
        RunLog,
        "usb host: {}",
        if up {
            "the connector is ours: keyboards, mice and controllers"
        } else {
            "the controller didn't come out of reset"
        }
    );
}

/// The connector back to the device controller, everything on it let go of,
/// the host controller in reset: before a game (it would write into the
/// shell's frozen RAM) and before the loader.
#[inline(never)]
#[optimize(size)]
pub(super) fn usb_host_stop(usb: &mut Option<&'static mut UsbIn>, shell: &mut Shell) {
    let Some(u) = usb else {
        return;
    };
    u.again_ms = None;
    if u.role.side() == Side::Host {
        let n = u.host.devices();
        u.host
            .stop(&mut rt::delay_us, &mut |e| usb_let_go(shell, e));
        port::to_device(&mut u.udc);
        u.role.switched(Side::Device);
        let _ = rp_logln!(
            RunLog,
            "usb host: stopped, {n} devices; the connector is the PC's"
        );
    }
}

/// After a game.
#[inline(never)]
#[optimize(size)]
pub(super) fn usb_host_again(usb: &mut Option<&'static mut UsbIn>, now_ms: u32) {
    if let Some(u) = usb {
        usb_take(u, now_ms);
    }
}

/// The device database on the card.
struct Shelf<'a>(&'a mut Option<(Card, u32)>);

impl Shelf<'_> {
    fn stream(&mut self, path: &str, each: &mut dyn FnMut(&[u8])) -> bool {
        let Some((c, start)) = self.0.as_mut() else {
            return false;
        };
        rp_hal_x51v::cardsink::settle_sd();
        let Ok(mut vol) = AnyVolume::mount(&mut *c, *start) else {
            return false;
        };
        rp_today::cardread::with(|scratch| {
            vol.read_range(path, 0, u64::MAX, scratch, &mut |chunk| each(chunk))
                .is_ok()
        })
    }
}

impl Book for Shelf<'_> {
    fn device(&mut self, vendor: u16, product: u16) -> Option<usb::Usb> {
        let mut s = |each: &mut dyn FnMut(&[u8])| self.stream("RetroPane/usb/usb.rpdb", each);
        usb::find_usb_streamed(&mut s, vendor, product).ok()?
    }
    fn pad(&mut self, vendor: u16, product: u16) -> Option<rp_devdb::Pad> {
        let mut s = |each: &mut dyn FnMut(&[u8])| self.stream(PADS_PATH, each);
        rp_devdb::find_pad_streamed(&mut s, vendor, product).ok()?
    }
    fn keys(&mut self, country: u8) -> Option<KeyMap> {
        if country == 0 {
            return None;
        }
        let mut s = |each: &mut dyn FnMut(&[u8])| self.stream("RetroPane/usb/keys.rpdb", each);
        let l = usb::find_keys_streamed(&mut s, country).ok()??;
        let _ = rp_logln!(RunLog, "usb host: its keys are {}", l.name());
        Some(l.map)
    }
}

/// How soon the loop should look again (ms), when no interrupt comes first.
pub(super) fn usb_host_wait(usb: Option<&UsbIn>) -> u32 {
    usb.map_or(u32::MAX, |u| u.host.quiet_ms())
}

/// One pass of the loop: what came from the devices, into the shell as a
/// Bluetooth keyboard's or mouse's is ([`bt_action`]).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
#[optimize(size)]
pub(super) fn usb_host_pass(
    usb: &mut Option<&'static mut UsbIn>,
    shell: &mut Shell,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
    input_ms: &mut u64,
    back: &mut bool,
    key_act: &mut Action,
    key_redraw: &mut bool,
    gfx: &mut rp_graphics::Graphics<'static, Mmio, Vram>,
) {
    let Some(u) = usb else {
        return;
    };
    let ms = now_ms as u32;
    if u.irq.take() {
        u.host.controller().ack();
        u.irq.done();
    }
    if u.again_ms.is_some_and(|t| ms.wrapping_sub(t) as i32 >= 0) {
        u.again_ms = None;
        usb_take(u, ms);
    }
    let mut failed = false;
    u.host.poll(ms, &mut Shelf(card), &mut |e| match e {
        Event::Action(a) => {
            *input_ms = now_ms;
            match bt_action(shell, a) {
                Action::BackToLoader => *back = true,
                a @ (Action::OpenProgram(_)
                | Action::Changed(_)
                | Action::Game(_)
                | Action::Recorder(_)) => *key_act = a,
                Action::Redraw => *key_redraw = true,
                _ => {}
            }
        }
        Event::Joined { ids: (v, p), kind } => {
            let _ = rp_logln!(
                RunLog,
                "usb host: {v:04x}:{p:04x} joined at {ms} ms: {kind:?}"
            );
        }
        Event::Left { ids: (v, p) } => {
            let _ = rp_logln!(RunLog, "usb host: {v:04x}:{p:04x} left at {ms} ms");
        }
        Event::Unusable { ids } => {
            let _ = rp_logln!(
                RunLog,
                "usb host: {ids:04x?} answered at {ms} ms, no use for it"
            );
        }
        Event::Failed => failed = true,
    });
    if failed {
        let _ = rp_logln!(
            RunLog,
            "usb host: the controller failed at {ms} ms, again in 1 s"
        );
        u.host
            .stop(&mut rt::delay_us, &mut |e| usb_let_go(shell, e));
        u.again_ms = Some(ms.wrapping_add(1_000));
    }
    let epoch = gfx.memory_epoch();
    let (engine, mem) = gfx.two_d().parts();
    let at = shell.pointer();
    pointer_plane(&mut u.arrow, &mut u.shown, at, &mut engine.regs, mem, epoch);
}
