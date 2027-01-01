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
use rp_drv_pxa_udc::{Layout, Udc};
use rp_drv_sdcard::{BLOCK, SdCard, mbr_partitions};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::{Mmio, dma_map, rt};
use rp_hal_x51v::MBX_VRAM_SIZE;
use rp_hal_x51v::devices::{self, RunLog};

use crate::orders::{PIECE, serve};

type Card = SdCard<PxaMmc<Mmio, Dma>>;

const SD_DETECT: u8 = 12;

macro_rules! log {
    ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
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
    let mut say = |t: core::fmt::Arguments<'_>| {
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
    let mut card = sd_card(&mut gpio);
    if card.is_none() {
        say(format_args!("No SD card: the cable alone."));
    }
    let Some(pool) = devices::take_ram_pool_bytes() else {
        rp_image::fail("no RAM pool")
    };
    let (Some(udc), Some(mut dma)) = (rt::take_udc(), rt::take_dma(dma_map::UDC)) else {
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
    log!("RP-USB-LINK up");
    let work = &mut work[..2 * PIECE];
    if !serve(&mut udc, &mut dma, &mut card, bufs, work, &mut say) {
        let s = udc.stats();
        say(format_args!(
            "No order from the PC for 2 min: {} resets, {} setups, configured {}, open {}",
            s.resets,
            s.setups,
            udc.configured(),
            udc.host_open()
        ));
    }
    say(format_args!("Done."));
    log!("RP-USB-LINK done");
    rp_image::finish()
}
