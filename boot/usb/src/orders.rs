//! The orders themselves, over whatever port, card and DMA channel the caller
//! has: `rp-usb`'s own (`link.rs`), or RetroPane's while it runs
//! (`shell/today/src/image/usblink.rs`), so the system's own figure is taken
//! with everything of it in memory.

use rp_drv_pxa_udc::{Bulk, Udc};
use rp_fat::AnyVolume;
use rp_hal_api::{BlockDevice, DmaEngine};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::{Mmio, dma_map, rt};

/// A card's block.
const BLOCK: usize = 512;

/// One transfer's bytes: [`serve`] wants two of them, and as much to work in.
pub const PIECE: usize = 32 * 1024;
const _: () = assert!(PIECE <= dma_map::max_bytes(dma_map::UDC));
/// The one file it makes, removed at the end.
const PATH: &str = "rp-usb-link.tmp";
/// A transfer that stands still this long is over (the PC gave up).
const STILL: u32 = 10 * rt::TICK_HZ;

/// A bulk packet, full.
const PACKET: usize = 64;

/// No order for this long and it goes back to the loader by itself: a port
/// Windows wouldn't open cost the owner a reset by hand (2026-12-26).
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

struct Usb<'a> {
    udc: &'a mut Udc<Mmio>,
    dma: &'a mut Dma,
    /// The port left to its DMA while a piece is under way, looked at once a
    /// millisecond instead of without a pause (order `C`). The X51v sent
    /// some 133 words too many in 32 KB while its registers were read
    /// without a pause: a packet left with an old last word in it, the
    /// right one in the next (2026-12-31).
    calm: bool,
    /// The DMA's burst to the PC (32 bytes, the driver's own; orders `6` and
    /// `8`: 16 and 8, R1512).
    burst: u32,
}

impl Usb<'_> {
    /// Until the armed transfer ends. False: a bus error, a reset or a PC
    /// that stopped.
    fn wait(&mut self, ep: Bulk, len: usize) -> bool {
        let t0 = rt::ticks();
        let ok = loop {
            if let Some(ok) = self.dma.done() {
                break ok;
            }
            if self.calm {
                let t = rt::ticks();
                rt::sleep_until(t.wrapping_add(rt::TICK_HZ / 1000), || false);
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
        let port = Udc::<Mmio>::dma_port(Bulk::SerialIn);
        let ok = self.udc.configured()
            && if self.burst == 32 {
                self.dma.arm_to_device(port, buf)
            } else {
                self.dma.arm_to_device_sized(port, buf, self.burst)
            };
        if ok {
            self.udc.set_dma(Bulk::SerialIn, true);
        }
        ok
    }

    /// `buf` to the PC by the processor alone, a packet at a time through the
    /// driver's own ring (order `P`, R1512). False: the PC stopped.
    fn by_hand(&mut self, buf: &[u8]) -> bool {
        let (mut at, mut t0) = (0, rt::ticks());
        while at < buf.len() {
            let n = self.udc.write(&buf[at..]);
            if n > 0 {
                (at, t0) = (at + n, rt::ticks());
            }
            self.udc.poll();
            rt::check_in();
            if !self.udc.configured() || rt::ticks().wrapping_sub(t0) > STILL {
                return false;
            }
        }
        true
    }

    /// The answer to the PC, gone. Checked in the while: three answers no PC
    /// read were 30 s without, all the watchdog gives (2026-12-31).
    fn say(&mut self, b: &[u8]) {
        self.udc.write(b);
        let t0 = rt::ticks();
        while self.udc.tx_pending() > 0 && rt::ticks().wrapping_sub(t0) < STILL {
            self.udc.poll();
            rt::check_in();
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
    usb: &mut Usb<'_>,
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

struct Bench<'a, C> {
    usb: Usb<'a>,
    card: &'a mut Option<(C, u32)>,
    bufs: &'a mut [u8],
    work: &'a mut [u8],
}

impl<C: BlockDevice> Bench<'_, C> {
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
            // The same bytes sent six ways (R1512: packets left with an old
            // last word): as the driver does, looked at seldom, in smaller
            // bursts, by the processor, with the clocks the OS takes away on
            // again. Each way alone differs from `S`.
            b'S' | b'C' | b'6' | b'8' | b'P' | b'K' => {
                usb.calm = what == b'C';
                usb.burst = match what {
                    b'6' => 16,
                    b'8' => 8,
                    _ => 32,
                };
                let clocks = rt::clock_enables();
                if what == b'K' {
                    // (FFUART, the USB host, the camera: `unused::CLOCKS`)
                    for b in [6, 10, 24] {
                        rt::enable_clock(b);
                    }
                }
                let (mut at, mut ok) = (0, true);
                while ok && at < total {
                    let n = PIECE.min(total - at);
                    ok = if what == b'P' {
                        usb.by_hand(&bufs[..n])
                    } else {
                        usb.give(&bufs[..n]) && usb.wait(Bulk::SerialIn, n)
                    };
                    at += n;
                }
                if what == b'K' {
                    rt::set_clock_enables(clocks);
                }
                (usb.calm, usb.burst) = (false, 32);
                ok.then_some(()).ok_or("the PC stopped")
            }
            b'W' => {
                let (card, start) = card.as_mut().ok_or("no SD card")?;
                let mut vol = AnyVolume::mount(&mut *card, *start).map_err(|e| e.name())?;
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
                let mut vol = AnyVolume::mount(&mut *card, *start).map_err(|e| e.name())?;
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

/// Answers the PC until `Q`, or until it sends nothing for [`QUIET`] (false),
/// then removes the test's file. `bufs` is two [`PIECE`]s, on a cache line,
/// `work` as much. `say` is told every answer.
pub fn serve<C: BlockDevice>(
    udc: &mut Udc<Mmio>,
    dma: &mut Dma,
    card: &mut Option<(C, u32)>,
    bufs: &mut [u8],
    work: &mut [u8],
    say: &mut dyn FnMut(core::fmt::Arguments<'_>),
) -> bool {
    for (b, i) in bufs.iter_mut().zip(0u32..) {
        *b = (i.wrapping_mul(0x9E37_79B1) >> 24) as u8;
    }
    let mut bench = Bench {
        usb: Usb {
            udc,
            dma,
            calm: false,
            burst: 32,
        },
        card,
        bufs,
        work,
    };
    let ended = loop {
        let Some((what, total)) = bench.usb.order() else {
            break false;
        };
        if what == b'Q' {
            break true;
        }
        // Stuck on purpose, so a check can prove the way back from one: the
        // X51v's two stops of 2026-12-31 ended in the watchdog's reset.
        // With a size, in the middle of sending a piece, as both were: the
        // DMA runs and the endpoint is its own when the way back begins.
        if what == b'H' {
            say(format_args!("stuck, as ordered"));
            if total > 0 {
                let _ = bench.usb.give(&bench.bufs[..PIECE]);
            }
            loop {
                core::hint::spin_loop();
            }
        }
        let t0 = rt::ticks();
        // (the cards are an order's alone only while it is one of theirs: held
        // off them, the log keeps a crash's report from the card as well, and
        // the X51v's two stops left none, 2026-12-31)
        let cards = matches!(what, b'W' | b'R');
        if cards {
            rp_hal_x51v::cardsink::hold(true);
        }
        let r = bench.answer(what, total);
        bench.usb.calm = false;
        if cards {
            rp_hal_x51v::cardsink::hold(false);
        }
        let took = rt::ticks().wrapping_sub(t0) / (rt::TICK_HZ / 1000);
        // (what went wrong goes to the PC too, before anything else: on
        // 2026-12-31 the X51v answered `e` and stopped before its log had it)
        match r {
            Ok(()) => bench.usb.say(b"k"),
            Err(why) => {
                bench.usb.say(b"e");
                bench.usb.say(why.as_bytes());
                bench.usb.say(b"\n");
            }
        }
        say(format_args!(
            "{} {total} bytes in {took} ms: {}",
            char::from(what),
            r.err().unwrap_or("ok")
        ));
    };
    if let Some((card, start)) = bench.card.as_mut()
        && let Ok(mut vol) = AnyVolume::mount(&mut *card, *start)
    {
        let _ = vol.remove(PATH);
        say(format_args!("the test file removed"));
    }
    ended
}
