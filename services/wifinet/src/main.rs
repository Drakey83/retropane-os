//! ADR-0041 S3: the Wi-Fi service as the OS will run it, alone, with no
//! test steps of its own: `rp_wifi::radio::Radio` brings the chip up the
//! way `rp-wifistart` proved, `rp_wifi::session::Session` joins the
//! network (open, WPA2's PSK or WPA3's SAE, whichever it offers, WPA3
//! first), gets an address and answers ARP, and `rp_wifi::radio::serve`
//! serves it from the chip's interrupt line (GPIO107) with the processor
//! asleep between frames (R3, R657).
//!
//! 1. Power as found: only a chip Windows Mobile left running is touched.
//! 2. The firmware and the network file from the card (the passphrase's
//!    length is all that is ever logged).
//! 3. ADR-0029's generator (only for a protected network: our address, the
//!    SAE scalars, the nonce).
//! 4. The chip up.
//! 5. Listening on channels 1-11 for the network.
//! 6. The session: the join, the keys, an address (DHCP), announced.
//! 7. The gateway by ARP, 10 pings of 600 bytes (three chained blocks each
//!    way), then 10 s idle on the network: every frame served from the
//!    interrupt line, the longest gap between two reads of the ring, how
//!    much of it the processor slept.
//!
//! Without a network file it looks for the emulator's RetroPane-WPA2
//! (its test passphrase) or RetroPane-AP (open).
//!
//! Rule 0: Windows Mobile runs Wi-Fi as three programs passing state
//! through the registry (the miniport, WZC, the DHCP client) and polls the
//! card's ring from a 10 ms timer; ours is one session machine driven from
//! the chip's own interrupt, every ending named, the processor idle
//! between frames.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once the run is over, whatever happened.
pub const MARKER: &str = "RETROPANE-WIFINET-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_crypto::drbg::Generator;
    use rp_drv_acx100::frame::{Bss, Protection};
    use rp_drv_acx100::{Image, MAX_FRAME, Window};
    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;
    use rp_net::arp::{self, Arp};
    use rp_net::ip;
    use rp_net::stack::Stack;
    use rp_net::tcp::State;
    use rp_wifi::radio::{self, Air, Counts, Event, Out, Radio};
    use rp_wifi::session::{Secret, Session};
    use rp_wifi_x51v as board;
    use rp_wlan::ccmp::snap;

    use super::MARKER;

    rp_image::entry!(main);

    /// Steps shown on the screen (the label-the-screen rule).
    const STEPS: u32 = 8;
    /// Room for the MAC firmware (43,532 B in ROMs A08 and L11).
    const FILE_ROOM: usize = 64 * 1024;
    /// Room for the radio's firmware (1,976 B).
    const RADIO_ROOM: usize = 8 * 1024;
    /// The FAT's working room.
    const FAT_ROOM: usize = 64 * 1024;
    /// The network file's room.
    const NET_ROOM: usize = 256;
    /// Words read back per piece of the download.
    const BACK_WORDS: usize = 1024;
    /// A channel's listen: two beacon intervals and a margin (wifistart's).
    const DWELL_US: u64 = 215_000;
    /// The emulator's test networks and passphrase (never the owner's).
    const TEST_AP: &[u8] = b"RetroPane-AP";
    const TEST_WPA2: &[u8] = b"RetroPane-WPA2";
    const TEST_PASS: &[u8] = b"retropane-test";
    /// The join, keys and address must finish in this.
    const UP_MS: u64 = 20_000;
    /// The gateway's answer to ARP or a ping must come in this.
    const ANSWER_MS: u64 = 1_000;
    /// The idle served at the end.
    const IDLE_MS: u64 = 10_000;
    /// A nap's longest: the ring read well inside R3's 100 ms even with no
    /// interrupt.
    const NAP_US: u32 = 20_000;
    /// The pings' payload: 600 bytes (three chained blocks each way).
    const PING: [u8; 600] = {
        let mut a = [0u8; 600];
        let mut i = 0;
        while i < 600 {
            a[i] = b"RetroPane "[i % 10];
            i += 1;
        }
        a
    };

    fn us_since(t0: u32) -> u64 {
        u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
    }

    /// A poll's pause inside a chip command.
    fn pause() {
        rt::delay_us(20);
        rt::check_in();
    }

    /// The run's clock in microseconds (the listen's).
    fn clock_us() -> u64 {
        CLOCK.with(|c| {
            let now = rt::ticks();
            c.1 += u64::from(now.wrapping_sub(c.0));
            c.0 = now;
            c.1 * 1_000_000 / u64::from(rt::TICK_HZ)
        })
    }

    /// The clock's last tick and the ticks counted (no wrap after 22 min).
    static CLOCK: rt::Global<(u32, u64)> = rt::Global::new((0, 0));

    /// The chip's interrupt line, once taken.
    static WAKE: rt::Global<Option<rt::IrqLine>> = rt::Global::new(None);

    /// What serving measured: naps, naps the chip ended, microseconds
    /// asleep, the longest gap between two reads of the ring (us).
    static NAPS: rt::Global<(u32, u32, u64, u64)> = rt::Global::new((0, 0, 0, 0));

    /// The processor asleep until the chip's line falls or `max_us`.
    fn nap(max_us: u32) {
        let t = rt::ticks();
        if WAKE.with(|w| w.is_none()) {
            rt::check_in();
            return;
        }
        let at = t.wrapping_add((u64::from(max_us) * u64::from(rt::TICK_HZ) / 1_000_000) as u32);
        rt::sleep_until(at, || false);
        let woke = WAKE.with(|w| {
            w.as_mut().is_some_and(|l| {
                let fired = l.take();
                if fired {
                    l.done();
                }
                fired
            })
        });
        let slept = us_since(t);
        NAPS.with(|n| {
            n.0 += 1;
            n.1 += u32::from(woke);
            n.2 += slept;
        });
        rt::check_in();
    }

    /// The frame buffers, off the stack.
    struct Bufs {
        rx: [u8; MAX_FRAME],
        out: [u8; MAX_FRAME],
        pkt: [u8; 1600],
    }

    /// The stack, in a `static` (built at compile time: its 13 KiB of
    /// sockets never pass through the stack).
    static NET: rt::Global<Net> = rt::Global::new(Net::new([0; 6]));

    /// The stack's sockets (ADR-0041 S3c): two connections, 2 KiB to send
    /// and 4 KiB received each.
    type Net = Stack<2, 2048, 4096>;

    static BUFS: rt::Slot<Bufs> = rt::Slot::new();

    /// Serves `s` from the interrupt line until `want` says done or
    /// `limit_ms` (the session's clock) passes: whether `want` was met.
    /// Never inlined: the serving loop keeps its own small frame, not
    /// `run`'s 4 KiB (xtask/src/frames.rs).
    #[inline(never)]
    fn serve_until<B: rp_hal_api::RegisterBus>(
        r: &mut Radio<B>,
        s: &mut Session<'_>,
        (bufs, t0, counts): (&mut Bufs, u32, &mut Counts),
        limit_ms: u64,
        want: &mut dyn FnMut(Out<'_>) -> bool,
        until: &mut dyn FnMut(&mut Net) -> bool,
    ) -> bool {
        let Bufs { rx, out, pkt } = bufs;
        let mut met = false;
        let mut last = rt::ticks();
        loop {
            let now = us_since(t0) / 1000;
            let gap = us_since(last);
            NAPS.with(|n| n.3 = n.3.max(gap));
            last = rt::ticks();
            radio::serve(
                r,
                s,
                now,
                (&mut rx[..], &mut out[..]),
                &mut |o| {
                    if let Out::Payload(t, p) = o {
                        net_input(t, p, now);
                    }
                    met |= want(o);
                },
                counts,
            );
            // the stack's packets out through the session
            while let Some((mac, t, n)) = net_poll(now, &mut pkt[..]) {
                if let Some(m) = s.send(mac, t, &pkt[..n], &mut out[..]) {
                    let _ = r.send(&out[..m]);
                }
            }
            met |= NET.with(|net| until(net));
            if met || now >= limit_ms || s.down().is_some() {
                return met;
            }
            nap(NAP_US);
        }
    }

    /// Step 7's name lookup and web page over the stack, with random
    /// values from `r16`. Never inlined: its locals stay off `run`'s
    /// frame, which the join's deepest path (SAE) runs through.
    #[inline(never)]
    fn fetch<B: rp_hal_api::RegisterBus>(
        out: &mut Log<'_, '_>,
        (r, s): (&mut Radio<B>, &mut Session<'_>),
        (bufs, t0, counts): (&mut Bufs, u32, &mut Counts),
        gw: [u8; 4],
        r16: [u8; 32],
    ) {
        let id = u16::from_le_bytes([r16[0], r16[1]]);
        let case = u64::from_le_bytes([
            r16[2], r16[3], r16[4], r16[5], r16[6], r16[7], r16[8], r16[9],
        ]);
        // ports from the dynamic range (RFC 6335), random
        let dport = 49_152 | u16::from_le_bytes([r16[10], r16[11]]) & 0x3FFF;
        let tport = 49_152 | u16::from_le_bytes([r16[12], r16[13]]) & 0x3FFF;
        let iss = u32::from_le_bytes([r16[14], r16[15], r16[16], r16[17]]);
        let lookup_t0 = rt::ticks();
        let mut name = None;
        if NET
            .with(|n| n.resolve("example.com", (id, case, dport)))
            .is_ok()
        {
            let limit = us_since(t0) / 1000 + 4 * ANSWER_MS;
            serve_until(
                r,
                s,
                (&mut *bufs, t0, &mut *counts),
                limit,
                &mut |_| false,
                &mut |n| {
                    name = n.resolved();
                    name.is_some()
                },
            );
        }
        let _ = match name {
            Some(Ok(a)) => writeln!(
                out,
                "  example.com is {}.{}.{}.{} ({} us)",
                a[0],
                a[1],
                a[2],
                a[3],
                us_since(lookup_t0)
            ),
            other => writeln!(out, "  example.com not looked up: {other:?}"),
        };
        let page_t0 = rt::ticks();
        let (mut bytes, mut first) = (0usize, [0u8; 40]);
        let mut first_n = 0;
        let mut sent = false;
        let mut done = false;
        if let Some(c) = NET.with(|n| n.connect((gw, 80), tport, iss)) {
            let mut ask = [0u8; 64];
            let mut w = Cursor(&mut ask, 0);
            let _ = write!(
                w,
                "GET / HTTP/1.0\r\nHost: {}.{}.{}.{}\r\n\r\n",
                gw[0], gw[1], gw[2], gw[3]
            );
            let asked = w.1;
            let limit = us_since(t0) / 1000 + 3 * ANSWER_MS;
            serve_until(
                r,
                s,
                (&mut *bufs, t0, &mut *counts),
                limit,
                &mut |_| false,
                &mut |n| {
                    let Some(t) = n.tcp(c) else { return true };
                    if !sent && t.state() == State::Established {
                        sent = t.write(&ask[..asked]) == asked;
                    }
                    let mut b = [0u8; 256];
                    loop {
                        let k = t.read(&mut b);
                        if k == 0 {
                            break;
                        }
                        let room = (first.len() - first_n).min(k);
                        first[first_n..first_n + room].copy_from_slice(&b[..room]);
                        first_n += room;
                        bytes += k;
                    }
                    // the page ends when the router closes its side
                    if matches!(t.state(), State::CloseWait | State::Closed(_)) {
                        t.close();
                        done = true;
                    }
                    done
                },
            );
            NET.with(|n| n.release(c));
        }
        let line = first[..first_n]
            .split(|&b| b == b'\r' || b == b'\n')
            .next()
            .unwrap_or(&[]);
        let _ = writeln!(
            out,
            "  the router's page: {bytes} bytes in {} us, \"{}\"{}",
            us_since(page_t0),
            core::str::from_utf8(line).unwrap_or("?"),
            if done { "" } else { " (not finished)" }
        );
    }

    static BSS: rt::Slot<Bss> = rt::Slot::new();
    // `None` until the session is built in it (`Session::start_in`: no
    // copy of its ~2 KB on the way, the stack rule)
    static SESSION2: rt::Slot<Option<Session<'static>>> = rt::Slot::new();

    /// Joins `bss` again with `secret` (step 8: WPA2 on a network that
    /// took us by WPA3), up to an address.
    #[inline(never)]
    fn rejoin<B: rp_hal_api::RegisterBus>(
        out: &mut Log<'_, '_>,
        r: &mut Radio<B>,
        (sta, bss, rsn): ([u8; 6], &'static Bss, &'static [u8]),
        secret: Secret,
        (snonce, xid): ([u8; 32], u32),
        bufs: &mut Bufs,
    ) {
        if let Err(e) = r.join(bss) {
            let _ = writeln!(out, "  JOIN refused: {e:?}");
            return;
        }
        let t0 = rt::ticks();
        let mut counts = Counts::default();
        let mut a = None;
        let Some(slot) = SESSION2.put_with(|| None) else {
            return;
        };
        a = Some(Session::start_in(
            slot,
            (sta, bss, rsn),
            secret,
            (snonce, xid, None),
            0,
            &mut bufs.out,
        ));
        let Some(s) = slot.as_mut() else {
            return;
        };
        let Some(a) = a else { return };
        radio::first(r, a, &bufs.out, &mut |_| {}, &mut counts);
        let (mut joined_ms, mut lease) = (None, None);
        let up = serve_until(
            r,
            s,
            (bufs, t0, &mut counts),
            UP_MS,
            &mut |o| match o {
                Out::Event(Event::Joined(_)) => {
                    joined_ms = Some(us_since(t0) / 1000);
                    false
                }
                Out::Event(Event::Up(l)) => {
                    lease = Some(l);
                    true
                }
                _ => false,
            },
            &mut |_| false,
        );
        if joined_ms.is_some() {
            r.joined(bss, xid);
        }
        match lease.filter(|_| up) {
            Some(l) => {
                let _ = writeln!(
                    out,
                    "  WPA2 (PSK): joined at {} ms, address {}.{}.{}.{} at {} ms; chip errors {}",
                    joined_ms.unwrap_or(0),
                    l.addr[0],
                    l.addr[1],
                    l.addr[2],
                    l.addr[3],
                    us_since(t0) / 1000,
                    r.errors()
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "  WPA2 not up after {} ms: joined {joined_ms:?}, ended {:?}, {counts:?}",
                    us_since(t0) / 1000,
                    s.down()
                );
            }
        }
    }
    // `None` until the session is built in it (`Session::start_in`: no
    // copy of its ~2 KB on the way, the stack rule)
    static SESSION: rt::Slot<Option<Session<'static>>> = rt::Slot::new();

    /// A payload into the stack. Never inlined, like [`net_poll`]: the
    /// stack's frames are live only while it runs, not reserved in
    /// `serve_until`'s beside the session's (the X51v's run measured
    /// 12.8 KiB deep with them together, 2026-12-09).
    #[inline(never)]
    fn net_input(t: u16, p: &[u8], now: u64) {
        NET.with(|net| net.input(t, p, now));
    }

    /// The stack's next packet into `pkt`.
    #[inline(never)]
    fn net_poll(now: u64, pkt: &mut [u8]) -> Option<([u8; 6], u16, usize)> {
        NET.with(|net| net.poll(now, pkt))
    }

    /// A writer into a fixed buffer (the request's line).
    struct Cursor<'a>(&'a mut [u8], usize);

    impl Write for Cursor<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let end = self.1 + s.len();
            let to = self.0.get_mut(self.1..end).ok_or(core::fmt::Error)?;
            to.copy_from_slice(s.as_bytes());
            self.1 = end;
            Ok(())
        }
    }

    /// Lines kept while the radio works (a line written as it came cost
    /// 148 ms on the X51v, longer than the ring lasts unread, R652).
    struct Held {
        buf: [u8; 8 * 1024],
        len: usize,
    }

    static HELD: rt::Global<Held> = rt::Global::new(Held {
        buf: [0; 8 * 1024],
        len: 0,
    });

    /// Writes to the screen and the run log, or into memory while the
    /// radio works (`held`).
    struct Log<'a, 'b> {
        con: &'a mut Console<'b>,
        held: bool,
    }

    impl Log<'_, '_> {
        fn hold(&mut self, on: bool) {
            if !on {
                let con = &mut *self.con;
                HELD.with(|h| {
                    for line in h.buf[..h.len].split_inclusive(|&b| b == b'\n') {
                        let _ = con.write_str(core::str::from_utf8(line).unwrap_or(""));
                        devices::log_write(line);
                        rt::check_in();
                    }
                    h.len = 0;
                });
            }
            self.held = on;
            rp_hal_x51v::cardsink::hold(on);
        }
    }

    impl Write for Log<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let kept = self.held
                && HELD.with(|h| {
                    let fits = h.len + s.len() <= h.buf.len();
                    if fits {
                        h.buf[h.len..h.len + s.len()].copy_from_slice(s.as_bytes());
                        h.len += s.len();
                    }
                    fits
                });
            if !kept {
                let _ = self.con.write_str(s);
                devices::log_write(s.as_bytes());
            }
            Ok(())
        }
    }

    fn main() -> ! {
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            rp_image::fail("no display")
        };
        let (plane, _) = Display::new(regs).adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let mut con = Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        );
        let mut out = Log {
            con: &mut con,
            held: false,
        };
        let _ = writeln!(out, "RetroPane Wi-Fi (the service alone, ADR-0041 S3)");
        run(&mut out);
        out.hold(false);
        rp_hal_x51v::cardsink::flush();
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }

    #[inline(never)]
    fn run(out: &mut Log<'_, '_>) {
        // 1. Power as found: nothing is switched here.
        let _ = writeln!(out, "step 1 of {STEPS}: power as found");
        let (Some(gpio_bus), Some((bus, table))) = (rt::take_gpio(), devices::take_cpld()) else {
            let _ = writeln!(out, "  GPIO or CPLD unavailable");
            return;
        };
        let mut gpio = Gpio::new(gpio_bus);
        let (mut cpld, _) = Cpld::adopt(bus, table);
        let reset_high = gpio.read(board::WIFI_RESET);
        let was = board::running(|r| cpld.shadow(r), reset_high);
        let _ = writeln!(
            out,
            "  found {} (GPIO89 {})",
            if was { "powered and running" } else { "off" },
            u8::from(reset_high)
        );
        // R681: the OS's switch powers the chip itself. Off by our
        // sequence, then on by it, so both directions are proven before
        // the OS relies on them (docs/hw/cpld.md, Dell's and AxDroid's)
        board::power_down(&mut gpio, &mut cpld);
        let off = !board::running(|r| cpld.shadow(r), gpio.read(board::WIFI_RESET));
        let t0 = rt::ticks();
        let on = board::power_up(&mut gpio, &mut cpld);
        let _ = writeln!(
            out,
            "  our power-down: {}; our power-up: {} in {} us",
            if off { "off" } else { "NOT off" },
            if on { "running" } else { "NOT running" },
            us_since(t0)
        );
        if !on {
            return;
        }

        // 2. The files.
        let _ = writeln!(
            out,
            "step 2 of {STEPS}: the firmware and the network from the card"
        );
        let Some(scratch) = devices::take_scratch() else {
            let _ = writeln!(out, "  no scratch memory");
            return;
        };
        let (mac_room, rest) = scratch.split_at_mut(FILE_ROOM);
        let (radio_room, rest) = rest.split_at_mut(RADIO_ROOM);
        let (fat, rest) = rest.split_at_mut(FAT_ROOM);
        let (netf, rest) = rest.split_at_mut(NET_ROOM);
        let Some(back) = rp_hal_mem::bytes_as_words_mut(&mut rest[..BACK_WORDS * 4]) else {
            let _ = writeln!(out, "  scratch not word-aligned");
            return;
        };
        let [mac_len, radio_len, net_len] = board::read_files(
            [
                (board::MAC_FILE, mac_room),
                (board::RADIO_FILE, radio_room),
                (board::NETWORK_FILE, netf),
            ],
            fat,
        );
        let net = net_len.ok().and_then(|n| board::network(&netf[..n]));
        match net {
            Some((ssid, pass)) => {
                let _ = writeln!(
                    out,
                    "  the network: \"{}\", a passphrase of {} characters",
                    core::str::from_utf8(ssid).unwrap_or("?"),
                    pass.len()
                );
            }
            None => {
                let _ = writeln!(out, "  no network file: the emulator's test networks");
            }
        }
        let (mac, radio) = match (mac_len, radio_len) {
            (Ok(m), Ok(r)) => {
                match (Image::parse(&mac_room[..m]), Image::parse(&radio_room[..r])) {
                    (Ok(m), Ok(r)) => (m, r),
                    (m, r) => {
                        let _ = writeln!(
                            out,
                            "  a firmware refused whole: {:?} {:?}",
                            m.err(),
                            r.err()
                        );
                        return;
                    }
                }
            }
            (m, r) => {
                let _ = writeln!(out, "  the firmware: {:?} {:?}", m.err(), r.err());
                return;
            }
        };
        let _ = writeln!(out, "  both firmwares checked whole");

        // 3. The generator, for a protected network of the owner's.
        let _ = writeln!(out, "step 3 of {STEPS}: the random source");
        let mut rng: Option<Generator> = if net.is_some() {
            let g = board::generator(out);
            if g.is_none() {
                return;
            }
            g
        } else {
            let _ = writeln!(
                out,
                "  not needed: the emulator's networks take fixed test values"
            );
            None
        };
        // locally administered, unicast: random with the generator (no
        // device tracking across networks), else from the clock
        let t = rng.as_mut().map_or(rt::ticks().to_le_bytes(), |g| {
            let b = g.bytes32();
            [b[0], b[1], b[2], b[3]]
        });
        let sta = [0x02, 0x52, t[0], t[1], t[2], t[3]];

        // 4. The chip.
        let _ = writeln!(out, "step 4 of {STEPS}: the chip up");
        let Some((_attr, common, _timings)) = devices::take_wifi() else {
            let _ = writeln!(out, "  the Wi-Fi windows are unavailable");
            return;
        };
        let t0 = rt::ticks();
        out.hold(true);
        let mut r = match Radio::bring_up(
            Window::new(common, board::DIRECT_BELOW),
            (&mac, &radio),
            back,
            sta,
            pause,
        ) {
            Ok(r) => r,
            Err((stage, e)) => {
                let _ = writeln!(out, "  stopped at {stage:?}: {e:?}");
                return;
            }
        };
        WAKE.with(|w| *w = rt::take_gpio_irq(board::WIFI_IRQ, rt::Edge::Falling));
        let _ = writeln!(
            out,
            "  up in {} us: both firmwares, the rings, our address {sta:02X?}, the interrupt line {}",
            us_since(t0),
            if WAKE.with(|w| w.is_some()) {
                "taken"
            } else {
                "not taken (polling)"
            }
        );

        // 5. Listening for the network.
        let _ = writeln!(out, "step 5 of {STEPS}: listening for the network");
        let Some(bufs) = BUFS.put_with(|| Bufs {
            rx: [0; MAX_FRAME],
            out: [0; MAX_FRAME],
            pkt: [0; 1600],
        }) else {
            return;
        };
        let wanted = |b: &Bss| match net {
            Some((ssid, _)) => b.name() == ssid,
            None => b.name() == TEST_WPA2 || b.name() == TEST_AP,
        };
        let mut found: Option<(Bss, u8)> = None;
        let t0 = rt::ticks();
        for channel in 1..=board::CHANNELS {
            let mut hit = None;
            let heard = r.listen(
                channel,
                DWELL_US,
                clock_us,
                &mut bufs.rx,
                &mut |b, level| {
                    if hit.is_none() && wanted(b) && b.b_joins {
                        hit = Some((*b, level));
                    }
                },
            );
            if let Err(e) = heard {
                let _ = writeln!(out, "  channel {channel} not taken: {e:?}");
            }
            if hit.is_some() {
                found = hit;
                break;
            }
        }
        let Some((bss, level)) = found else {
            let _ = writeln!(
                out,
                "  not heard on channels 1-{} in {} us",
                board::CHANNELS,
                us_since(t0)
            );
            return;
        };
        let lock = match bss.protection {
            Protection::Open => "open",
            Protection::Wep => "WEP",
            Protection::Wpa => "WPA",
            Protection::Rsn if bss.sae_ccmp && bss.psk_ccmp => "WPA2/WPA3",
            Protection::Rsn if bss.sae_ccmp => "WPA3",
            Protection::Rsn => "WPA2",
        };
        let _ = writeln!(
            out,
            "  heard \"{}\" on channel {}, {lock}, level {level} ({} dBm), in {} us",
            core::str::from_utf8(bss.name()).unwrap_or("?"),
            bss.channel,
            rp_drv_acx100::level_dbm(level),
            us_since(t0)
        );

        // 6. The session.
        let _ = writeln!(out, "step 6 of {STEPS}: joined, keyed and addressed");
        let pass = net.map(|(_, p)| p).or(Some(TEST_PASS));
        let mut draw = || rng.as_mut().map_or([0x5A; 32], Generator::bytes32);
        let (secret, our_rsn) = match board::secret(&bss, pass, sta, &mut draw) {
            Ok(s) => s,
            Err(why) => {
                let _ = writeln!(out, "  not joined: {why:?}");
                return;
            }
        };
        let kind = match secret {
            Secret::Open => "open",
            Secret::Psk(_) => "WPA2 (PSK)",
            Secret::Sae(_) => "WPA3 (SAE)",
        };
        let (snonce, xid) = match rng.as_mut() {
            Some(g) => {
                let b = g.bytes32();
                (g.bytes32(), u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            }
            None => ([0x52; 32], 0x5250_0001),
        };
        // WPA2's key too when the network takes both (a mixed WPA2/WPA3
        // router): step 8 joins again by WPA2, so both are checked on one
        // network; made now, before the passphrase is wiped
        let wpa2 = match (&secret, pass) {
            (Secret::Sae(_), Some(p)) => board::secret_wpa2(&bss, p).ok(),
            _ => None,
        };
        // the passphrase wiped once the secrets are made
        netf.fill(0);
        if let Err(e) = r.join(&bss) {
            let _ = writeln!(out, "  JOIN refused: {e:?}");
            return;
        }
        let t0 = rt::ticks();
        let mut counts = Counts::default();
        // the network and the session in static slots, off `run`'s frame
        // (1.6 KiB that the join's deepest path otherwise carries: the
        // X51v measured 12.4 KiB deep with it there, 2026-12-09)
        let Some(bss) = BSS.put_with(|| bss) else {
            return;
        };
        let bss: &'static Bss = bss;
        let mut a = None;
        let Some(slot) = SESSION.put_with(|| None) else {
            return;
        };
        a = Some(Session::start_in(
            slot,
            (sta, bss, our_rsn),
            secret,
            (snonce, xid, None),
            0,
            &mut bufs.out,
        ));
        let Some(s) = slot.as_mut() else {
            return;
        };
        let Some(a) = a else { return };
        let mut s = s;
        radio::first(&mut r, a, &bufs.out, &mut |_| {}, &mut counts);
        let mut joined_ms = None;
        let mut lease = None;
        let seed = xid;
        let up = serve_until(
            &mut r,
            &mut s,
            (bufs, t0, &mut counts),
            UP_MS,
            &mut |o| match o {
                Out::Event(Event::Joined(_)) => {
                    joined_ms = Some(us_since(t0) / 1000);
                    false
                }
                Out::Event(Event::Up(l)) => {
                    lease = Some(l);
                    true
                }
                _ => false,
            },
            &mut |_| false,
        );
        if joined_ms.is_some() {
            r.joined(&bss, seed);
        }
        let Some(l) = lease.filter(|_| up) else {
            let _ = writeln!(
                out,
                "  not up after {} ms ({kind}): joined {joined_ms:?}, ended {:?}, {counts:?}",
                us_since(t0) / 1000,
                s.down()
            );
            return;
        };
        let _ = writeln!(
            out,
            "  {kind}: joined at {} ms, address {}.{}.{}.{} at {} ms",
            joined_ms.unwrap_or(0),
            l.addr[0],
            l.addr[1],
            l.addr[2],
            l.addr[3],
            us_since(t0) / 1000
        );

        // 7. The gateway, the pings, the idle.
        let _ = writeln!(
            out,
            "step 7 of {STEPS}: the gateway, 10 pings, a name, a web page, 10 s idle"
        );
        let Some(gw) = l.router else {
            let _ = writeln!(out, "  the network named no gateway");
            return;
        };
        let mut req = [0u8; arp::LEN];
        Arp::request(sta, l.addr, gw).write(&mut req);
        let mut gw_mac = None;
        if let Some(n) = s.send([0xFF; 6], snap::ARP, &req, &mut bufs.out) {
            let _ = r.send(&bufs.out[..n]);
        }
        let limit = us_since(t0) / 1000 + ANSWER_MS;
        serve_until(
            &mut r,
            &mut s,
            (bufs, t0, &mut counts),
            limit,
            &mut |o| match o {
                Out::Payload(snap::ARP, p) => match Arp::parse(p) {
                    Some(a) if a.op == 2 && a.spa == gw => {
                        gw_mac = Some(a.sha);
                        true
                    }
                    _ => false,
                },
                _ => false,
            },
            &mut |_| false,
        );
        let Some(gw_mac) = gw_mac else {
            let _ = writeln!(out, "  the gateway didn't answer ARP");
            return;
        };
        let _ = writeln!(
            out,
            "  gateway {}.{}.{}.{} at {gw_mac:02X?}",
            gw[0], gw[1], gw[2], gw[3]
        );
        let mut answered = 0u32;
        let (mut lo, mut hi, mut sum) = (u64::MAX, 0u64, 0u64);
        for seq in 1..=10u16 {
            let Some(n) = ip::echo(
                &mut bufs.pkt,
                (l.addr, gw),
                false,
                (0x5250, seq),
                seq,
                &PING,
            ) else {
                break;
            };
            let Some(m) = s.send(gw_mac, snap::IPV4, &bufs.pkt[..n], &mut bufs.out) else {
                break;
            };
            let sent_at = rt::ticks();
            let _ = r.send(&bufs.out[..m]);
            let limit = us_since(t0) / 1000 + ANSWER_MS;
            let mut got = false;
            serve_until(
                &mut r,
                &mut s,
                (bufs, t0, &mut counts),
                limit,
                &mut |o| {
                    if let Out::Payload(snap::IPV4, p) = o
                        && let Ok(p) = ip::parse(p)
                        && let Ok((true, 0x5250, q, data)) = ip::parse_echo(&p)
                        && q == seq
                        && data == PING
                    {
                        got = true;
                    }
                    got
                },
                &mut |_| false,
            );
            if got {
                let us = us_since(sent_at);
                answered += 1;
                (lo, hi, sum) = (lo.min(us), hi.max(us), sum + us);
            }
        }
        let _ = writeln!(
            out,
            "  pings answered {answered} of 10, us min {} max {hi} mean {}",
            if answered > 0 { lo } else { 0 },
            sum / u64::from(answered.max(1))
        );
        // the stack: a name looked up through the network's server, then
        // the router's web page over TCP (both stay inside the network
        // but the lookup, which the router forwards: a reserved name,
        // RFC 2606)
        NET.with(|n| {
            n.set_mac(sta);
            n.set_lease(Some(l));
        });
        let r16 = rng.as_mut().map_or([0x52; 32], Generator::bytes32);
        fetch(
            out,
            (&mut r, &mut s),
            (&mut *bufs, t0, &mut counts),
            gw,
            r16,
        );
        // the idle: the ring served from the line, the processor asleep
        NAPS.with(|n| *n = (0, 0, 0, 0));
        let idle_t0 = rt::ticks();
        let limit = us_since(t0) / 1000 + IDLE_MS;
        serve_until(
            &mut r,
            &mut s,
            (bufs, t0, &mut counts),
            limit,
            &mut |_| false,
            &mut |_| false,
        );
        let idle_us = us_since(idle_t0).max(1);
        let (naps, woke, slept, gap) = NAPS.with(|n| *n);
        let _ = writeln!(
            out,
            "  idle {} ms: asleep {}.{}%, {naps} naps ({woke} ended by the chip), longest unread {} us (R3: under 100000)",
            idle_us / 1000,
            slept * 100 / idle_us,
            slept * 1000 / idle_us % 10,
            gap
        );
        let _ = writeln!(
            out,
            "  served: {counts:?}; the link: {:?}; the stack: {:?}; chip errors {}; still up {}",
            s.link().map(|k| k.stats),
            NET.with(|n| n.stats),
            r.errors(),
            s.up()
        );
        // 8. WPA2 on the same network, when it takes both: first leave
        // (sealed under WPA3, so the router lets us straight back in)
        if wpa2.is_some()
            && let Some(n) = s.leave(&mut bufs.out)
        {
            let _ = r.send(&bufs.out[..n]);
            let until = rt::ticks();
            while r.sent().is_none() && us_since(until) < 50_000 {
                nap(NAP_US);
            }
        }
        let _ = writeln!(out, "step 8 of {STEPS}: joined again by WPA2");
        match wpa2 {
            None => {
                let _ = writeln!(out, "  the network takes one kind only: step 6 was it");
            }
            Some((secret2, rsn2)) => {
                let (snonce, xid) = match rng.as_mut() {
                    Some(g) => {
                        let b = g.bytes32();
                        (g.bytes32(), u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    }
                    None => ([0x53; 32], 0x5250_0002),
                };
                rejoin(out, &mut r, (sta, bss, rsn2), secret2, (snonce, xid), bufs);
            }
        }
        // the chip's line quiet before the loader takes over
        r.chip().interrupts_out(0);
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
