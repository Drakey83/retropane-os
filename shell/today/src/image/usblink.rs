//! USB to the PC timed inside the running system (`RP_USB_LINK=1`, a test
//! image only): Dell's own orders (`tools/wmbench/usb-link.ps1`) answered
//! over the system's port, card and buffers, everything else of it in
//! memory, as Dell's were with Windows Mobile running. The port has the
//! test's own USB number in such a build, so the PC's relay leaves it alone.
//! Ten seconds after the start it answers until the PC is done, then the
//! loader again. The orders are `rp-usb`'s. The log's worker writes in the
//! loop's sleeps, and this is one pass without any: so each order's line is put
//! on the card between two orders, and what goes wrong is told to the PC too
//! (2026-12-31: two stops left nothing behind).

use rp_hal_pxa27x::{dma_map, rt};
use rp_hal_x51v::devices::RunLog;
use rp_log_macro::rp_logln;

use super::Card;
use super::state::Loop;

#[path = "../../../../boot/usb/src/orders.rs"]
mod orders;

pub(super) const ON: bool = option_env!("RP_USB_LINK").is_some();
const START_MS: u64 = 10_000;
/// The longest the orders may take, all in one pass of the loop, whose own
/// watch would end them after a minute: 16 MB each way three times over, with
/// the card and without, is about five. (A PC that stops is noticed long
/// before: `orders`' own limits.)
const LONGEST_MS: u32 = 15 * 60_000;

/// Once, when its time has come: the whole test. The way back is the
/// unattended tests' (`auto_back_ms`).
#[inline(never)]
#[optimize(size)]
pub(super) fn pass(ls: &mut Loop<'static>, card: &mut Option<(Card, u32)>, now_ms: u64) {
    if now_ms < START_MS || ls.auto_back_ms.is_some() {
        return;
    }
    ls.auto_back_ms = Some(now_ms);
    let Some(n) = ls.net.as_mut() else {
        let _ = rp_logln!(RunLog, "usb link: no port");
        return;
    };
    let Some(mut dma) = rt::take_dma(dma_map::UDC) else {
        let _ = rp_logln!(RunLog, "usb link: no DMA channel");
        return;
    };
    let at = ls.net_buf.as_ptr().align_offset(32);
    let Some(room) = ls.net_buf.get_mut(at..at + 4 * orders::PIECE) else {
        let _ = rp_logln!(RunLog, "usb link: no room");
        return;
    };
    let (bufs, work) = room.split_at_mut(2 * orders::PIECE);
    let _ = rp_logln!(RunLog, "usb link: ready for the PC at {now_ms} ms");
    rp_hal_x51v::cardsink::flush();
    rt::loop_pass(LONGEST_MS);
    let ended = orders::serve(&mut n.udc, &mut dma, card, bufs, work, &mut |t| {
        let _ = rp_logln!(RunLog, "usb link: {t}");
        rp_hal_x51v::cardsink::flush();
    });
    let s = n.udc.stats();
    let _ = rp_logln!(
        RunLog,
        "usb link: {}; {} resets, {} setups",
        if ended {
            "done"
        } else {
            "No order from the PC for 2 min"
        },
        s.resets,
        s.setups
    );
}
