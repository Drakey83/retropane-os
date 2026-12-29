//! `RP_USB_LINK` (R1151): the plain USB transfer `rp-wmredo` answers under
//! Windows Mobile (`tools/wmbench/rp-wmdrivers.c`, port 5711), answered over
//! RetroPane's own link, so both systems' USB is timed by the PC with the
//! same orders (`tools/wmbench/usb-link.ps1 -Com COMn`). An order is a letter
//! and four bytes, how many: `W` that many to a file on the SD card, `R` them
//! back, `N` taken and dropped, `S` sent from memory, `Q` the end; each but
//! the last answered by `k` when it is done, or `e` where it couldn't be.
//!
//! Rule 0: Windows Mobile takes a piece, writes it, then takes the next (537
//! KB/s in, against 904 with no card). Here one half of the buffer fills by
//! the USB controller's DMA while the card takes the other, so the slower of
//! the two sets the pace, not their sum.

use core::fmt::Write;

use rp_drv_cpld::Cpld;
use rp_drv_mbx_display::Display;
use rp_drv_mbx_display::console::Console;
use rp_drv_pxa_gpio::Gpio;
use rp_drv_pxa_mmc::PxaMmc;
use rp_drv_pxa_udc::{Bulk, Layout, Udc};
use rp_drv_sdcard::{BLOCK, SdCard, mbr_partitions};
use rp_fat::AnyVolume;
use rp_hal_api::DmaEngine;
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::{Mmio, dma_map, rt};
use rp_hal_x51v::MBX_VRAM_SIZE;
use rp_hal_x51v::devices::{self, RunLog};

type Card = SdCard<PxaMmc<Mmio, Dma>>;

const PIECE: usize = 32 * 1024;
const _: () = assert!(PIECE <= dma_map::max_bytes(dma_map::UDC));
/// The one file it makes, removed at the end.
const PATH: &str = "rp-usb-link.tmp";
const SD_DETECT: u8 = 12;
/// A transfer that stands still this long is over (the PC gave up).
const STILL: u32 = 10 * rt::TICK_HZ;

macro_rules! log {
    ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
}

/// A bulk packet, full.
const PACKET: usize = 64;

/// No order for this long and it goes back to the loader by itself: a port
/// Windows wouldn't open cost the user a reset by hand (2026-12-26).
const QUIET: u32 = 120 * rt::TICK_HZ;

/// A cache line: where the DMA may start.
const LINE: usize = 32;

/// A piece being filled: the bytes the ring had, then the DMA's, put down
/// `from` there.
#[derive(Clone, Copy)]
struct Flight {
    had: usize,
    from: usize,
    dma: usize,
}

struct Usb {
    udc: Udc<Mmio>,
    dma: Dma,
}

impl Usb {
    /// Until the armed transfer ends. False: a bus error, a reset or a PC
    /// that stopped.
    fn wait(&mut self, ep: Bulk, len: usize) -> bool {
        let t0 = rt::ticks();
        let ok = loop {
            if let Some(ok) = self.dma.done() {
                break ok;
            }
            // (endpoint 0 and a reset; the endpoint itself is the DMA's)
            self.udc.poll();
            rt::check_in();
            if !self.udc.dma_on(ep) || rt::ticks().wrapping_sub(t0) > STILL {
                self.dma.abort();
                break false;
            }
        };
        if ok && ep == Bulk::SerialIn {
            self.udc.dma_in_end(ep, len);
        }
        self.udc.set_dma(ep, false);
        ok
    }

    /// Begins filling `buf`: what a poll already took into the ring first,
    /// then whole packets by DMA. An order that shared its packet with data
    /// leaves every later packet across two pieces, and the DMA takes whole
    /// cache lines only (it refused such a piece: every one answered `e`).
    /// So it fills from the next line on and [`Self::taken`] closes the gap,
    /// then takes the piece's last bytes through the ring, which keeps the
    /// rest of that packet for the next piece.
    fn take(&mut self, buf: &mut [u8]) -> Option<Flight> {
        let had = self.udc.out_state().2.min(buf.len());
        let had = self.udc.read(&mut buf[..had]);
        let from = had.next_multiple_of(LINE).min(buf.len());
        let dma = (buf.len() - from) / PACKET * PACKET;
        if dma > 0 {
            let ok = self.udc.configured()
                && self.dma.arm_from_device(
                    Udc::<Mmio>::dma_port(Bulk::SerialOut),
                    &mut buf[from..from + dma],
                );
            if !ok {
                return None;
            }
            self.udc.set_dma(Bulk::SerialOut, true);
        }
        Some(Flight { had, from, dma })
    }

    /// Until `buf`, begun by [`Self::take`], is full.
    fn taken(&mut self, buf: &mut [u8], f: Flight) -> bool {
        if f.dma > 0 && !self.wait(Bulk::SerialOut, f.dma) {
            return false;
        }
        if f.from != f.had {
            buf.copy_within(f.from..f.from + f.dma, f.had);
        }
        let mut at = f.had + f.dma;
        let t0 = rt::ticks();
        while at < buf.len() {
            self.udc.poll();
            rt::check_in();
            at += self.udc.read(&mut buf[at..]);
            if !self.udc.configured() || rt::ticks().wrapping_sub(t0) > STILL {
                return false;
            }
        }
        true
    }

    fn give(&mut self, buf: &[u8]) -> bool {
        let ok = self.udc.configured()
            && self
                .dma
                .arm_to_device(Udc::<Mmio>::dma_port(Bulk::SerialIn), buf);
        if ok {
            self.udc.set_dma(Bulk::SerialIn, true);
        }
        ok
    }

    /// One byte to the PC, gone.
    fn say(&mut self, b: u8) {
        self.udc.write(&[b]);
        let t0 = rt::ticks();
        while self.udc.tx_pending() > 0 && rt::ticks().wrapping_sub(t0) < STILL {
            self.udc.poll();
        }
    }

    /// The next order; none if the PC sends nothing for [`QUIET`].
    fn order(&mut self) -> Option<(u8, usize)> {
        let (mut head, mut n) = ([0u8; 5], 0);
        let t0 = rt::ticks();
        while n < 5 {
            self.udc.poll();
            rt::check_in();
            if rt::ticks().wrapping_sub(t0) > QUIET {
                return None;
            }
            if self.udc.host_open() {
                n += self.udc.read(&mut head[n..]);
            } else {
                n = 0;
            }
        }
        let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
        Some((head[0], len as usize))
    }
}

/// `total` bytes taken, each piece given to `put` while the next arrives.
fn receive(
    usb: &mut Usb,
    total: usize,
    bufs: &mut [u8],
    put: &mut dyn FnMut(usize, &[u8]) -> bool,
) -> bool {
    let (mut a, mut b) = bufs.split_at_mut(PIECE);
    let piece = |at: usize| PIECE.min(total - at);
    let mut at = 0;
    let Some(mut armed) = usb.take(&mut a[..piece(0)]) else {
        return false;
    };
    while at < total {
        let (here, n) = (at, piece(at));
        if !usb.taken(&mut a[..n], armed) {
            return false;
        }
        at += n;
        if at < total {
            match usb.take(&mut b[..piece(at)]) {
                Some(k) => armed = k,
                None => return false,
            }
        }
        if !put(here, &a[..n]) {
            if at < total {
                let _ = usb.taken(&mut b[..piece(at)], armed);
            }
            return false;
        }
        core::mem::swap(&mut a, &mut b);
    }
    true
}

struct Bench<'a> {
    usb: Usb,
    card: Option<(Card, u32)>,
    bufs: &'a mut [u8],
    work: &'a mut [u8],
}

impl Bench<'_> {
    fn answer(&mut self, what: u8, total: usize) -> Result<(), &'static str> {
        let Self {
            usb,
            card,
            bufs,
            work,
        } = self;
        if total == 0 || !total.is_multiple_of(BLOCK) {
            return Err("a size that isn't whole blocks");
        }
        match what {
            b'N' => receive(usb, total, bufs, &mut |_, _| true)
                .then_some(())
                .ok_or("the PC stopped"),
            b'S' => {
                let mut at = 0;
                while at < total {
                    let n = PIECE.min(total - at);
                    if !usb.give(&bufs[..n]) || !usb.wait(Bulk::SerialIn, n) {
                        return Err("the PC stopped");
                    }
                    at += n;
                }
                Ok(())
            }
            b'W' => {
                let (card, start) = card.as_mut().ok_or("no SD card")?;
                let mut vol = AnyVolume::mount(card, *start).map_err(|e| e.name())?;
                let _ = vol.remove(PATH);
                let s = vol.stage(PATH, total, work).map_err(|e| e.name())?;
                let mut bad = None;
                let ok = receive(usb, total, bufs, &mut |at, p| {
                    let r = vol.stage_write(&s, (at / BLOCK) as u32, p);
                    bad = r.err().map(|e| e.name());
                    bad.is_none()
                });
                if !ok {
                    return Err(bad.unwrap_or("the PC stopped"));
                }
                vol.commit(PATH, s, work).map_err(|e| e.name())?;
                Ok(())
            }
            b'R' => {
                let (card, start) = card.as_mut().ok_or("no SD card")?;
                let mut vol = AnyVolume::mount(card, *start).map_err(|e| e.name())?;
                // Each piece copied beside the card's own buffer, so the
                // card reads the next while it goes.
                let (mut a, mut b) = bufs.split_at_mut(PIECE);
                let (mut ok, mut out, mut sent) = (true, 0, 0);
                vol.read_back(PATH, work, &mut |piece| {
                    for p in piece.chunks(PIECE) {
                        ok = ok && (out == 0 || usb.wait(Bulk::SerialIn, out));
                        if !ok {
                            return;
                        }
                        a[..p.len()].copy_from_slice(p);
                        ok = usb.give(&a[..p.len()]);
                        out = p.len();
                        sent += out;
                        core::mem::swap(&mut a, &mut b);
                    }
                })
                .map_err(|e| e.name())?;
                if !ok || (out > 0 && !usb.wait(Bulk::SerialIn, out)) {
                    return Err("the PC stopped");
                }
                if sent == total {
                    Ok(())
                } else {
                    Err("another size")
                }
            }
            _ => Err("no such order"),
        }
    }
}

fn sd_card(gpio: &mut Gpio<Mmio>) -> Option<(Card, u32)> {
    gpio.make_input(SD_DETECT);
    if gpio.read(SD_DETECT) {
        return None;
    }
    let (mmc, dma) = (rt::take_mmc()?, rt::take_dma(dma_map::SD)?);
    let host = PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ);
    let mut card = SdCard::try_init(host).ok()?;
    card.host_mut().set_dma(true, true);
    let mut block = [0u8; BLOCK];
    card.read(0, &mut block).ok()?;
    let start = mbr_partitions(&block)
        .and_then(|p| p[0])
        .map_or(0, |p| p.start);
    Some((card, start))
}

/// Answers the PC until `Q`, then back to the loader.
pub fn run() -> ! {
    rt::init_mmu();
    let mut screen = rp_image::take_mbx().map(|(regs, vram)| {
        let (plane, _) = Display::new(regs).adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        )
    });
    let mut say = |t: core::fmt::Arguments| {
        log!("{t}");
        if let Some(c) = screen.as_mut() {
            let _ = c.write_fmt(t);
            let _ = c.write_str("\n");
        }
    };
    say(format_args!("USB speed, about 5 min. Nothing to do."));
    let Some(mut gpio) = rt::take_gpio().map(Gpio::new) else {
        rp_image::fail("no GPIO")
    };
    let Some(mut cpld) = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0) else {
        rp_image::fail("no CPLD")
    };
    // The CPLD doesn't read back: keep what the loader keeps on.
    cpld.set_backlight_enable(true);
    cpld.set_sd_power(true);
    let card = sd_card(&mut gpio);
    if card.is_none() {
        say(format_args!("No SD card: the cable alone."));
    }
    let Some(pool) = devices::take_ram_pool_bytes() else {
        rp_image::fail("no RAM pool")
    };
    let (Some(udc), Some(dma)) = (rt::take_udc(), rt::take_dma(dma_map::UDC)) else {
        rp_image::fail("no USB controller")
    };
    let mut udc = Udc::new(udc);
    // The serial port alone, as the OS: the drive of the default layout is
    // answered by nobody here, and Windows never opened the port beside it
    // (X51v, 2026-12-26).
    udc.set_layout(Layout::Serial);
    // A fresh device to the PC, the loader's way (docs/hw/udc.md T4).
    match rt::take_uhc() {
        Some(mut uhc) => {
            udc.unplug(&mut uhc, &mut rt::delay_us);
        }
        None => udc.disable(),
    }
    if udc.enable().is_err() {
        rp_image::fail("UDC enable")
    }
    let (bufs, work) = pool.split_at_mut(2 * PIECE);
    for (b, i) in bufs.iter_mut().zip(0u32..) {
        *b = (i.wrapping_mul(0x9E37_79B1) >> 24) as u8;
    }
    let mut bench = Bench {
        usb: Usb { udc, dma },
        card,
        bufs,
        work: &mut work[..2 * PIECE],
    };
    log!("RP-USB-LINK up");
    loop {
        let Some((what, total)) = bench.usb.order() else {
            let s = bench.usb.udc.stats();
            say(format_args!(
                "No order from the PC for 2 min: {} resets, {} setups, configured {}, open {}",
                s.resets,
                s.setups,
                bench.usb.udc.configured(),
                bench.usb.udc.host_open()
            ));
            break;
        };
        if what == b'Q' {
            break;
        }
        let t0 = rt::ticks();
        let r = bench.answer(what, total);
        let took = rt::ticks().wrapping_sub(t0) / (rt::TICK_HZ / 1000);
        bench.usb.say(if r.is_ok() { b'k' } else { b'e' });
        say(format_args!(
            "{} {total} bytes in {took} ms: {}",
            char::from(what),
            r.err().unwrap_or("ok")
        ));
    }
    if let Some((card, start)) = bench.card.as_mut()
        && let Ok(mut vol) = AnyVolume::mount(card, *start)
    {
        let _ = vol.remove(PATH);
        log!("the test file removed");
    }
    say(format_args!("Done."));
    log!("RP-USB-LINK done");
    rp_image::finish()
}
