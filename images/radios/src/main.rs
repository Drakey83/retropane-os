//! Both radios on the X51v with nobody there (the night of 2026-12-24): what
//! the open Wi-Fi and Bluetooth rows need measured that takes no eyes, no
//! hands and no second gadget. Every line is a count or a time: no
//! network's name, no address of anyone's device, no passphrase.
//!
//! 1. Power as found, the firmwares and the saved networks (the sealed
//!    store the Wireless app writes, else `network.txt`) from the card.
//! 2. ADR-0029's generator, timed.
//! 3. The chip up; three whole scans (R942: a start that hears nothing).
//!    Then each command sent after the receive ring was left unread, and
//!    the driver's own way with the ring flushed first: which of them the
//!    firmware falls silent after (R652, met in this image's first runs).
//! 4. Five joins of the saved network, timed part by part (R888): asking
//!    for any address, twice for the one it had, for any again, and as a new
//!    station (our address changed without a new bring-up).
//! 5. Pings; a look round the other channels while joined, the access point
//!    told we doze meanwhile (R888: whether a quick join can leave the list
//!    of networks for later); then the ring left unread 400 ms and the chip
//!    started again (its firmware restarted itself in none of six, 3 s
//!    unread among them), and the association carried on (R935), three times.
//! 6. The access point gone quiet (the receiver put on another channel):
//!    how long until the session says so, and the join after it (R935).
//! 7. Power save off, every beacon, every fifth (R693): pings, and how much
//!    of the idle the processor slept.
//! 8. Bluetooth powered up beside it: its start; Wi-Fi's traffic with
//!    Bluetooth idle, searching, and searching with the two told of each
//!    other (R673).
//! 9. Bluetooth's send queue by the radio's own local loopback (R748): the
//!    pieces a second a loop looking all the time, every 16 ms and every
//!    33 ms carries.
//! 10. Three searches one after another (R946). Nothing found is named or
//!     called.
//!
//! Then both radios as they were found.
//!
//! Rule 0: Dell tested its radios with a person and a second device; Linux's
//! `hcitool`/`iperf` need a peer. Ours takes the owner's own access point
//! and each radio's own test modes, so a night alone answers it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once the run is over, whatever happened.
pub const MARKER: &str = "RETROPANE-RADIOS-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_bt::coex;
    use rp_bt_x51v::{Power, Uart, ask, ask_with, bring_up_on};
    use rp_crypto::drbg::Generator;
    use rp_drv_acx100::frame::Bss;
    use rp_drv_acx100::join::Why;
    use rp_drv_acx100::{Image, MAX_FRAME, Window};
    use rp_drv_brf6150::{Port, h4, hci};
    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_hal_api::RegisterBus;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::{MBX_VRAM_SIZE, cardsink, devices};
    use rp_net::arp::{self, Arp};
    use rp_net::ip;
    use rp_wifi::radio::{self, Air, Counts, Event, Out, Radio};
    use rp_wifi::session::{Down, Session};
    use rp_wifi_x51v as board;
    use rp_wlan::ccmp::snap;

    use super::MARKER;

    rp_image::entry!(main);

    const STEPS: u32 = 10;
    const FILE_ROOM: usize = 64 * 1024;
    const RADIO_ROOM: usize = 8 * 1024;
    const FAT_ROOM: usize = 64 * 1024;
    const SCRIPT_ROOM: usize = 32 * 1024;
    /// What `bring_up_on` asks for: a script's room and FAT's.
    const BT_ROOM: usize = 96 * 1024;
    const SMALL: usize = 1024;
    const BACK_WORDS: usize = 1024;
    /// TI's script for the X51v's radio (its version names it).
    const SCRIPT: &str = "RetroPane/bt/TIInit_3_3_48.bts";
    /// A channel's listen: two beacon intervals and a margin (wifistart's).
    const DWELL_US: u64 = 215_000;
    const UP_MS: u64 = 20_000;
    const ANSWER_MS: u64 = 1_000;
    /// A nap's longest: the ring read well inside R3's 100 ms.
    const NAP_US: u32 = 20_000;
    /// Past this the rest is left out and the radios put back.
    const RUN_MS: u64 = 6 * 60 * 1000;
    /// The ring left unread this long restarts the firmware (acx100.md:
    /// about 150 ms with frames arriving).
    const UNREAD_MS: u32 = 400;
    /// The pings' payloads: small, and nearly a whole Ethernet frame.
    const DATA: [u8; 1400] = {
        let mut a = [0u8; 1400];
        let mut i = 0;
        while i < a.len() {
            a[i] = b"RetroPane "[i % 10];
            i += 1;
        }
        a
    };

    /// The clock's last tick and the ticks counted.
    static CLOCK: rt::Global<(u32, u64)> = rt::Global::new((0, 0));
    /// The chip's interrupt line, once taken.
    static WAKE: rt::Global<Option<rt::IrqLine>> = rt::Global::new(None);

    fn clock_us() -> u64 {
        CLOCK.with(|c| {
            let now = rt::ticks();
            c.1 += u64::from(now.wrapping_sub(c.0));
            c.0 = now;
            c.1 * 1_000_000 / u64::from(rt::TICK_HZ)
        })
    }

    fn now_ms() -> u64 {
        clock_us() / 1000
    }

    fn pause() {
        rt::delay_us(20);
        rt::check_in();
    }

    /// The processor asleep until the chip's line falls or `max_us`; the
    /// microseconds it slept.
    fn nap(max_us: u32) -> u64 {
        let t = clock_us();
        if WAKE.with(|w| w.is_none()) {
            rt::check_in();
            return 0;
        }
        let at = rt::ticks()
            .wrapping_add((u64::from(max_us) * u64::from(rt::TICK_HZ) / 1_000_000) as u32);
        rt::sleep_until(at, || false);
        WAKE.with(|w| {
            if let Some(l) = w.as_mut()
                && l.take()
            {
                l.done();
            }
        });
        rt::check_in();
        clock_us() - t
    }

    /// The run log, in memory while the radios work (the card and the
    /// screen are slower than the chip's ring lasts unread, R652), and the
    /// step's title on the screen.
    struct Log<'a, 'b> {
        con: &'a mut Console<'b>,
    }

    impl Log<'_, '_> {
        fn step(&mut self, k: u32, what: &str) {
            let _ = writeln!(self, "step {k} of {STEPS}: {what}");
            let _ = writeln!(self.con, "step {k} of {STEPS}: {what}");
        }
    }

    impl Write for Log<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            devices::log_write(s.as_bytes());
            Ok(())
        }
    }

    /// The frame buffers, off the stack.
    struct Bufs {
        rx: [u8; MAX_FRAME],
        out: [u8; MAX_FRAME],
        pkt: [u8; 1600],
    }

    static BUFS: rt::Slot<Bufs> = rt::Slot::new();
    static PORT: rt::Slot<Uart> = rt::Slot::new();
    static SESSION: rt::Slot<Option<Session<'static>>> = rt::Slot::new();

    /// The saved network's passphrase, wiped at the end.
    struct Pass([u8; board::saved::PASS], usize);

    impl Pass {
        fn wipe(&mut self) {
            self.0.fill(0);
            self.1 = 0;
            core::hint::black_box(&self.0);
        }
    }

    /// Wi-Fi as the steps use it.
    struct Wifi<B> {
        r: Radio<B>,
        mac: Image<'static>,
        rad: Image<'static>,
        back: &'static mut [u32],
        sta: [u8; 6],
        bufs: &'static mut Bufs,
        s: &'static mut Option<Session<'static>>,
        bss: Bss,
        pass: Pass,
        rng: Option<Generator>,
        counts: Counts,
        aid: u16,
        addr: [u8; 4],
        gw: Option<[u8; 4]>,
        gw_mac: Option<[u8; 6]>,
        seq: u16,
        /// The chip's restarts carried on from, and the longest (us).
        heals: u32,
        heal_us: u64,
        /// The longest the ring went unread, and the time asleep (us).
        gap_us: u64,
        slept_us: u64,
    }

    impl<B: RegisterBus> Wifi<B> {
        /// 32 random bytes (fixed ones on the emulator's test network).
        fn draw(&mut self) -> [u8; 32] {
            self.rng.as_mut().map_or([0x5A; 32], Generator::bytes32)
        }

        /// Serves the session for `ms` or until `want`; `side` runs each
        /// pass (Bluetooth's bytes). A chip that restarted is carried on.
        #[inline(never)]
        fn serve(
            &mut self,
            ms: u64,
            want: &mut dyn FnMut(Out<'_>) -> bool,
            side: &mut dyn FnMut(),
        ) -> bool {
            let end = now_ms() + ms;
            let mut last = clock_us();
            loop {
                let Some(s) = self.s.as_mut().filter(|s| s.down().is_none()) else {
                    // no session, or one over: the time and `side` all the same (the
                    // second run's searches were never read, its loopback
                    // never paced)
                    side();
                    let _ = self.r.flush();
                    if now_ms() >= end {
                        return false;
                    }
                    rt::delay_us(1000);
                    rt::check_in();
                    continue;
                };
                let at = clock_us();
                self.gap_us = self.gap_us.max(at - last);
                last = at;
                let now = at / 1000;
                let (mut met, mut joined, mut lease) = (false, None, None);
                radio::serve(
                    &mut self.r,
                    s,
                    now,
                    (&mut self.bufs.rx[..], &mut self.bufs.out[..]),
                    &mut |o| {
                        match o {
                            Out::Event(Event::Joined(aid)) => joined = Some(aid),
                            Out::Event(Event::Up(l)) => lease = Some((l.addr, l.router)),
                            _ => {}
                        }
                        met |= want(o);
                    },
                    &mut self.counts,
                );
                let over = s.down().is_some();
                if let Some(aid) = joined {
                    self.aid = aid;
                    self.r.joined(&self.bss, now as u32);
                }
                if let Some((a, g)) = lease {
                    (self.addr, self.gw) = (a, g);
                }
                if !over && self.r.restarted() {
                    let _ = self.heal();
                }
                side();
                let now = now_ms();
                if met || over || now >= end {
                    return met;
                }
                let left = (end - now) * 1000;
                self.slept_us += nap(left.min(u64::from(NAP_US)) as u32);
            }
        }

        /// The frames heard in `ms`, no session: how many.
        fn count(&mut self, ms: u64) -> u32 {
            let (mut n, end) = (0, now_ms() + ms);
            while now_ms() < end {
                n += self.r.hear(&mut self.bufs.rx, &mut |_, _| {}).unwrap_or(0);
                rt::delay_us(1000);
                rt::check_in();
            }
            n
        }

        /// The chip started again under the session (R8).
        #[inline(never)]
        fn heal(&mut self) -> Result<u64, (radio::Stage, rp_drv_acx100::Error)> {
            let t = clock_us();
            self.r
                .reload((&self.mac, &self.rad), self.back, self.sta, Some(&self.bss))?;
            if let Some(s) = self.s.as_mut() {
                s.chip_restarted(now_ms());
                if let Some(n) = s.doze_frame(false, &mut self.bufs.out) {
                    let _ = self.r.send(&self.bufs.out[..n]);
                }
            }
            let us = clock_us() - t;
            self.heals += 1;
            self.heal_us = self.heal_us.max(us);
            Ok(us)
        }

        /// One join of the saved network, asking for `ask` again or for any
        /// address: its parts' times on `out`; whether it is up.
        #[inline(never)]
        fn join(&mut self, out: &mut Log<'_, '_>, ask: Option<[u8; 4]>) -> bool {
            let t = clock_us();
            let made = {
                let rng = &mut self.rng;
                let mut draw = || rng.as_mut().map_or([0x5A; 32], Generator::bytes32);
                let pass = (self.pass.1 > 0).then(|| &self.pass.0[..self.pass.1]);
                board::secret(&self.bss, pass, self.sta, &mut draw)
            };
            let (secret, rsn) = match made {
                Ok(s) => s,
                Err(why) => {
                    let _ = writeln!(out, "  no secret: {why:?}");
                    return false;
                }
            };
            let secret_us = clock_us() - t;
            let (snonce, x) = (self.draw(), self.draw());
            let xid = u32::from_le_bytes([x[0], x[1], x[2], x[3]]);
            self.counts = Counts::default();
            let t = clock_us();
            let told = self
                .r
                .tune(self.bss.channel)
                .and_then(|()| self.r.join(&self.bss));
            if let Err(e) = told {
                let _ = writeln!(out, "  JOIN refused: {e:?}");
                return false;
            }
            *self.s = None;
            let a = Session::start_in(
                self.s,
                (self.sta, &self.bss, rsn),
                secret,
                (snonce, xid, ask),
                now_ms(),
                &mut self.bufs.out,
            );
            radio::first(
                &mut self.r,
                a,
                &self.bufs.out,
                &mut |_| {},
                &mut self.counts,
            );
            let mut joined = 0;
            let up = self.serve(
                UP_MS,
                &mut |o| match o {
                    Out::Event(Event::Joined(_)) => {
                        joined = clock_us() - t;
                        false
                    }
                    Out::Event(Event::Up(_)) => true,
                    _ => false,
                },
                &mut || {},
            );
            let _ = writeln!(
                out,
                "  secret {} ms, joined {} ms, {} at {} ms ({}); ended {:?}, {:?}",
                secret_us / 1000,
                joined / 1000,
                if up { "up" } else { "NOT up" },
                (clock_us() - t) / 1000,
                match ask {
                    None => "any address",
                    Some(a) if a == self.addr => "the address asked for",
                    Some(_) => "another address than asked for",
                },
                self.s.as_ref().and_then(Session::down),
                self.counts
            );
            up && self.gateway(out)
        }

        /// [`Self::join`] as the OS does it: refused for now, the time
        /// the access point names waited out; no answer at all, the chip
        /// started again; six tries at most.
        #[inline(never)]
        fn join_well(&mut self, out: &mut Log<'_, '_>, ask: Option<[u8; 4]>) -> bool {
            for _ in 0..6 {
                if self.join(out, ask) {
                    return true;
                }
                match self.s.as_ref().and_then(Session::down) {
                    Some(Down::Join(Why::Later(ms))) => {
                        let _ = writeln!(out, "  refused for now: again in {ms} ms");
                        let end = now_ms() + u64::from(ms);
                        while now_ms() < end {
                            let _ = self.r.flush();
                            nap(NAP_US);
                        }
                    }
                    down => {
                        *self.s = None;
                        let e = self.heal();
                        let _ = writeln!(out, "  ({down:?}) the chip started again: {e:?} us");
                    }
                }
            }
            false
        }

        /// The gateway's address on the link.
        #[inline(never)]
        fn gateway(&mut self, out: &mut Log<'_, '_>) -> bool {
            let Some(gw) = self.gw else {
                let _ = writeln!(out, "  the network named no gateway");
                return false;
            };
            for _ in 0..3 {
                let mut req = [0u8; arp::LEN];
                Arp::request(self.sta, self.addr, gw).write(&mut req);
                if let Some(s) = self.s.as_mut()
                    && let Some(n) = s.send([0xFF; 6], snap::ARP, &req, &mut self.bufs.out)
                {
                    let _ = self.r.send(&self.bufs.out[..n]);
                }
                let mut got = None;
                self.serve(
                    ANSWER_MS,
                    &mut |o| {
                        if let Out::Payload(snap::ARP, p) = o
                            && let Some(a) = Arp::parse(p)
                            && a.op == 2
                            && a.spa == gw
                        {
                            got = Some(a.sha);
                        }
                        got.is_some()
                    },
                    &mut || {},
                );
                if got.is_some() {
                    self.gw_mac = got;
                    return true;
                }
            }
            let _ = writeln!(out, "  the gateway didn't answer ARP");
            false
        }

        /// One ping of `len` bytes to the gateway: its time (us), or `None`.
        #[inline(never)]
        fn ping(&mut self, len: usize, side: &mut dyn FnMut()) -> Option<u64> {
            let (gw, mac) = (self.gw?, self.gw_mac?);
            self.seq = self.seq.wrapping_add(1);
            let (seq, data) = (self.seq, &DATA[..len]);
            let n = ip::echo(
                &mut self.bufs.pkt,
                (self.addr, gw),
                false,
                (0x5250, seq),
                seq,
                data,
            )?;
            let s = self.s.as_mut()?;
            let m = s.send(mac, snap::IPV4, &self.bufs.pkt[..n], &mut self.bufs.out)?;
            let t = clock_us();
            let _ = self.r.send(&self.bufs.out[..m]);
            self.serve(
                ANSWER_MS,
                &mut |o| {
                    if let Out::Payload(snap::IPV4, p) = o
                        && let Ok(p) = ip::parse(p)
                        && let Ok((true, 0x5250, q, d)) = ip::parse_echo(&p)
                    {
                        q == seq && d == data
                    } else {
                        false
                    }
                },
                side,
            )
            .then(|| clock_us() - t)
        }

        /// `n` pings of 600 bytes, 50 ms between them.
        #[inline(never)]
        fn pings(&mut self, out: &mut Log<'_, '_>, what: &str, n: u32) -> u32 {
            let (mut ok, mut lo, mut hi, mut sum) = (0u32, u64::MAX, 0u64, 0u64);
            for _ in 0..n {
                if let Some(us) = self.ping(600, &mut || {}) {
                    ok += 1;
                    (lo, hi, sum) = (lo.min(us), hi.max(us), sum + us);
                }
                self.serve(50, &mut |_| false, &mut || {});
            }
            let _ = writeln!(
                out,
                "  {what}: pings answered {ok} of {n}, us min {} mean {} max {hi}, level {:?}",
                if ok > 0 { lo } else { 0 },
                sum / u64::from(ok.max(1)),
                self.r.level()
            );
            ok
        }

        /// Pings of 1,400 bytes one behind the other for `ms`.
        #[inline(never)]
        fn traffic(&mut self, out: &mut Log<'_, '_>, what: &str, ms: u64, side: &mut dyn FnMut()) {
            let (t, mut ok, mut lost, mut hi) = (clock_us(), 0u64, 0u32, 0u64);
            let c0 = self.counts;
            while clock_us() - t < ms * 1000 && self.s.as_ref().is_some_and(Session::up) {
                match self.ping(1400, side) {
                    Some(us) => {
                        ok += 1;
                        hi = hi.max(us);
                    }
                    None => lost += 1,
                }
            }
            let us = (clock_us() - t).max(1);
            let _ = writeln!(
                out,
                "  {what}: {ok} round trips of 1,400 bytes in {} ms, {} KB/s both ways together, {lost} lost, the longest {hi} us, frames refused {}",
                us / 1000,
                ok * 2800 * 1000 / us,
                self.counts.refused - c0.refused
            );
        }

        /// Leaves the network as a station should.
        #[inline(never)]
        fn leave(&mut self) {
            if let Some(s) = self.s.as_mut()
                && let Some(n) = s.leave(&mut self.bufs.out)
            {
                let _ = self.r.send(&self.bufs.out[..n]);
                let t = now_ms();
                while self.r.sent().is_none() && now_ms() - t < 50 {
                    nap(5_000);
                }
            }
            *self.s = None;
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
        let _ = writeln!(
            con,
            "RetroPane radios (unattended)\nWi-Fi and Bluetooth, about 3 minutes; back to the loader by itself"
        );
        CLOCK.with(|c| c.0 = rt::ticks());
        let mut out = Log { con: &mut con };
        let _ = writeln!(out, "RetroPane radios (unattended)");
        cardsink::hold(true);
        run(&mut out);
        cardsink::hold(false);
        let _ = writeln!(out, "  the whole run {} ms", now_ms());
        cardsink::flush();
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }

    type BoardGpio = Gpio<rp_hal_pxa27x::Mmio>;

    /// The board's parts, and how each radio was found.
    #[inline(never)]
    fn run(out: &mut Log<'_, '_>) {
        out.step(1, "power as found, the card");
        let (Some(gpio_bus), Some((bus, table)), Some(scratch)) = (
            rt::take_gpio(),
            devices::take_cpld(),
            devices::take_scratch(),
        ) else {
            let _ = writeln!(out, "  GPIO, CPLD or scratch memory unavailable");
            return;
        };
        let mut gpio = Gpio::new(gpio_bus);
        let (mut cpld, _) = Cpld::adopt(bus, table);
        let wifi_was = board::running(|r| cpld.shadow(r), gpio.read(board::WIFI_RESET));
        let bt_was = rp_bt_x51v::powered(&cpld);
        let _ = writeln!(
            out,
            "  found: Wi-Fi {}, Bluetooth {}",
            if wifi_was { "on" } else { "off" },
            if bt_was { "on" } else { "off" }
        );
        work(out, &mut gpio, &mut cpld, scratch);
        // as found: a radio that was off is off again
        if bt_was {
            let _ = writeln!(out, "  Bluetooth left on, as found");
        } else if rp_bt_x51v::powered(&cpld) {
            rp_bt_x51v::power_down(&mut gpio, &mut cpld);
            let _ = writeln!(out, "  Bluetooth off again, as found");
        }
        if wifi_was {
            let _ = writeln!(out, "  Wi-Fi left on, as found, its line quiet");
        } else {
            board::power_down(&mut gpio, &mut cpld);
            let _ = writeln!(out, "  Wi-Fi off again, as found");
        }
    }

    /// The saved networks' passphrase for a network heard: the sealed
    /// store's, else `network.txt`'s, else the emulator's test network's.
    struct Known {
        store: Option<board::saved::Store>,
        text: Option<(usize, usize)>,
    }

    impl Known {
        fn any(&self) -> bool {
            self.store.is_some() || self.text.is_some()
        }

        /// `name`'s passphrase, if it is kept (empty: open).
        fn pass<'a>(&'a self, file: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
            if let Some(n) = self.store.as_ref().and_then(|s| s.get(name)) {
                return Some(n.pass());
            }
            if self.text.is_some() {
                return board::network(file)
                    .filter(|(n, _)| *n == name)
                    .map(|(_, p)| p);
            }
            (!self.any() && name == b"RetroPane-WPA2").then_some(&b"retropane-test"[..])
        }
    }

    #[inline(never)]
    fn work(
        out: &mut Log<'_, '_>,
        gpio: &mut BoardGpio,
        cpld: &mut rp_bt_x51v::BoardCpld,
        scratch: &'static mut [u8],
    ) {
        let (mac_room, rest) = scratch.split_at_mut(FILE_ROOM);
        let (rad_room, rest) = rest.split_at_mut(RADIO_ROOM);
        let (script, rest) = rest.split_at_mut(SCRIPT_ROOM);
        let (fat, rest) = rest.split_at_mut(FAT_ROOM);
        let (netf, rest) = rest.split_at_mut(SMALL);
        let (keyf, rest) = rest.split_at_mut(SMALL);
        let (savedf, rest) = rest.split_at_mut(4 * SMALL);
        let (backb, rest) = rest.split_at_mut(BACK_WORDS * 4);
        let bt_room = &mut rest[..BT_ROOM];
        let Some(back) = rp_hal_mem::bytes_as_words_mut(backb) else {
            let _ = writeln!(out, "  scratch not word-aligned");
            return;
        };
        let [mac_n, rad_n, script_n, net_n, key_n, saved_n] = board::read_files(
            [
                (board::MAC_FILE, &mut *mac_room),
                (board::RADIO_FILE, &mut *rad_room),
                (SCRIPT, &mut *script),
                (board::NETWORK_FILE, &mut *netf),
                (rp_bt::bonds::KEY_PATH, &mut *keyf),
                (board::saved::PATH, &mut *savedf),
            ],
            fat,
        );
        let mut known = Known {
            store: match (key_n, saved_n) {
                (Ok(32), Ok(n)) => keyf
                    .first_chunk::<32>()
                    .and_then(|k| board::saved::Store::open_in(k, &mut savedf[..n])),
                _ => None,
            },
            text: net_n
                .ok()
                .and_then(|n| board::network(&netf[..n]))
                .map(|(a, b)| (a.len(), b.len())),
        };
        keyf.fill(0);
        savedf.fill(0);
        let _ = writeln!(
            out,
            "  saved networks: {} in the sealed store ({:?}), {} in network.txt",
            known.store.as_ref().map_or(0, |s| s.iter().count()),
            saved_n.err(),
            usize::from(known.text.is_some())
        );
        let script_n = script_n.unwrap_or(0);
        let images = match (mac_n, rad_n) {
            (Ok(m), Ok(r)) => match (Image::parse(&mac_room[..m]), Image::parse(&rad_room[..r])) {
                (Ok(m), Ok(r)) => Some((m, r)),
                _ => None,
            },
            _ => None,
        };
        let Some((mac, rad)) = images else {
            let _ = writeln!(out, "  no whole firmware: {mac_n:?} {rad_n:?}");
            return;
        };

        out.step(2, "the random source");
        let t = clock_us();
        let rng = board::generator(out);
        let _ = writeln!(out, "  in {} ms", (clock_us() - t) / 1000);
        if rng.is_none() && known.any() {
            return;
        }

        out.step(3, "Wi-Fi up, three scans");
        let t = clock_us();
        board::power_down(gpio, cpld);
        if !board::power_up(gpio, cpld) {
            let _ = writeln!(out, "  the chip didn't power up");
            return;
        }
        let power_us = clock_us() - t;
        let Some((_attr, common, _timings)) = devices::take_wifi() else {
            let _ = writeln!(out, "  the Wi-Fi windows are unavailable");
            return;
        };
        let mut rng = rng;
        let b = rng.as_mut().map_or([0x5A; 32], Generator::bytes32);
        // locally administered, unicast: random (no tracking), as the OS's
        let sta = [0x02, 0x52, b[0], b[1], b[2], b[3]];
        let t = clock_us();
        let r = match Radio::bring_up(
            &mut Some(Window::new(common, board::DIRECT_BELOW)),
            (&mac, &rad),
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
            "  powered in {} ms, up in {} ms, the interrupt line {}",
            power_us / 1000,
            (clock_us() - t) / 1000,
            if WAKE.with(|w| w.is_some()) {
                "taken"
            } else {
                "not taken"
            }
        );
        let (Some(bufs), Some(s)) = (
            BUFS.put_with(|| Bufs {
                rx: [0; MAX_FRAME],
                out: [0; MAX_FRAME],
                pkt: [0; 1600],
            }),
            SESSION.put_with(|| None),
        ) else {
            return;
        };
        let mut r = r;
        let found = scans(out, &mut r, &mut bufs.rx, &known, netf);
        let mut pass = Pass([0; board::saved::PASS], 0);
        if let Some(b) = &found
            && let Some(p) = known.pass(netf, b.name())
        {
            pass.0[..p.len()].copy_from_slice(p);
            pass.1 = p.len();
        }
        netf.fill(0);
        if let Some(s) = known.store.as_mut() {
            s.wipe();
        }
        let Some(bss) = found else {
            let _ = writeln!(out, "  no saved network heard: the joins left out");
            r.chip().interrupts_out(0);
            bluetooth(
                out,
                gpio,
                cpld,
                (&script[..script_n], bt_room),
                None::<&mut Wifi<rp_hal_pxa27x::Mmio>>,
            );
            return;
        };
        let mut w = Wifi {
            r,
            mac,
            rad,
            back,
            sta,
            bufs,
            s,
            bss,
            pass,
            rng,
            counts: Counts::default(),
            aid: 0,
            addr: [0; 4],
            gw: None,
            gw_mac: None,
            seq: 0,
            heals: 0,
            heal_us: 0,
            gap_us: 0,
            slept_us: 0,
        };
        wifi_steps(out, &mut w);
        bluetooth(
            out,
            gpio,
            cpld,
            (&script[..script_n], bt_room),
            Some(&mut w),
        );
        w.leave();
        w.pass.wipe();
        let _ = writeln!(
            out,
            "  chip restarts carried on {}, the longest {} us; chip errors {}",
            w.heals,
            w.heal_us,
            w.r.errors()
        );
        // the chip's line quiet before the loader takes over
        w.r.chip().interrupts_out(0);
    }

    /// Three whole scans of channels 1-11: counts and the saved network's
    /// level each; the strongest of the saved network's access points.
    #[inline(never)]
    fn scans<B: RegisterBus>(
        out: &mut Log<'_, '_>,
        r: &mut Radio<B>,
        rx: &mut [u8],
        known: &Known,
        netf: &[u8],
    ) -> Option<Bss> {
        let mut best: Option<(Bss, u8)> = None;
        for k in 1..=3 {
            let t = clock_us();
            let (mut beacons, mut silent, mut ours) = (0u32, 0u32, None::<u8>);
            for channel in 1..=board::CHANNELS {
                let before = beacons;
                let e = r.listen(channel, DWELL_US, clock_us, rx, &mut |b, level| {
                    beacons += 1;
                    if b.b_joins && known.pass(netf, b.name()).is_some() {
                        ours = Some(ours.map_or(level, |o| o.max(level)));
                        if best.as_ref().is_none_or(|(_, l)| level > *l) {
                            best = Some((*b, level));
                        }
                    }
                });
                if let Err(e) = e {
                    let _ = writeln!(out, "  channel {channel} not taken: {e:?}");
                }
                silent += u32::from(beacons == before);
            }
            let _ = writeln!(
                out,
                "  scan {k}: {beacons} beacons, {silent} of {} channels silent, the saved network {}, in {} ms",
                board::CHANNELS,
                ours.map_or("not heard", |l| if l > 0 {
                    "heard"
                } else {
                    "heard at level 0"
                }),
                (clock_us() - t) / 1000
            );
        }
        if let Some((b, l)) = &best {
            let _ = writeln!(
                out,
                "  its strongest: channel {}, {:?}, SAE {}, level {l} ({} dBm)",
                b.channel,
                b.protection,
                b.sae_ccmp,
                rp_drv_acx100::level_dbm(*l)
            );
        }
        best.map(|(b, _)| b)
    }

    /// Steps 4 to 7.
    #[inline(never)]
    fn wifi_steps<B: RegisterBus>(out: &mut Log<'_, '_>, w: &mut Wifi<B>) {
        full_ring(out, w);
        out.step(4, "five joins, timed");
        let mut had = None;
        for (ask, new) in [
            (false, false),
            (true, false),
            (true, false),
            (false, false),
            (false, true),
        ] {
            if w.s.is_some() {
                w.leave();
                rt::delay_us(20_000);
            }
            if new {
                let b = w.draw();
                w.sta = [0x02, 0x52, b[0], b[1], b[2], b[3]];
                let e = w.r.station(w.sta);
                let _ = writeln!(out, "  a new station now ({e:?}):");
            }
            let up = w.join_well(out, had.filter(|_| ask));
            if up {
                had = Some(w.addr);
            }
        }
        if !w.s.as_ref().is_some_and(Session::up) && !w.join_well(out, None) {
            let _ = writeln!(out, "  no join: the steps that need one left out");
            return;
        }

        out.step(5, "the chip's own restart, carried on");
        w.pings(out, "before", 20);
        look_round(out, w);
        for k in 1..=3 {
            let heals = w.heals;
            // until it restarts, seen by its one status bit
            let (mut fell, mut ms) = (false, 0);
            while !fell && ms < UNREAD_MS {
                rt::delay_us(10_000);
                rt::check_in();
                ms += 10;
                fell = w.r.restarted();
            }
            let r = w.heal();
            let _ = writeln!(
                out,
                "  {k}: the ring unread {ms} ms: the chip {}, started again: {r:?} us",
                if fell { "restarted" } else { "kept running" }
            );
            w.pings(out, "after it", 10);
            if w.heals > heals + 1 {
                let _ = writeln!(out, "  (it restarted {} times more)", w.heals - heals - 1);
            }
        }
        let _ = writeln!(
            out,
            "  still up {}, ended {:?}",
            w.s.as_ref().is_some_and(Session::up),
            w.s.as_ref().and_then(Session::down)
        );

        out.step(6, "the access point gone quiet");
        // as far from its channel as 1-11 allows
        let away = if w.bss.channel > 5 { 1 } else { 11 };
        let e = w.r.tune(away);
        let t = clock_us();
        w.serve(20_000, &mut |_| false, &mut || {});
        let _ = writeln!(
            out,
            "  on channel {away} ({e:?}): ended {:?} after {} ms",
            w.s.as_ref().and_then(Session::down),
            (clock_us() - t) / 1000
        );
        w.join_well(out, had);
        if w.s.as_ref().is_some_and(Session::up) {
            w.pings(out, "after it", 10);
        }

        out.step(7, "power save");
        for (what, on, every) in [
            ("off", false, 0),
            ("every beacon", true, 0),
            ("every 5th beacon", true, 5),
        ] {
            if !w.s.as_ref().is_some_and(Session::up) || now_ms() > RUN_MS {
                break;
            }
            let e = w.r.power_save_every(w.aid, on, every);
            if let Some(s) = w.s.as_mut()
                && let Some(n) = s.doze_frame(on, &mut w.bufs.out)
            {
                let _ = w.r.send(&w.bufs.out[..n]);
            }
            w.serve(300, &mut |_| false, &mut || {});
            w.pings(out, what, 20);
            (w.slept_us, w.gap_us) = (0, 0);
            let (t, c) = (clock_us(), w.counts.taken);
            w.serve(5_000, &mut |_| false, &mut || {});
            let us = (clock_us() - t).max(1);
            let _ = writeln!(
                out,
                "  {what} ({e:?}): idle {} ms, asleep {}.{}%, {} frames, the ring unread {} us at most, restarts so far {}",
                us / 1000,
                w.slept_us * 100 / us,
                w.slept_us * 1000 / us % 10,
                w.counts.taken - c,
                w.gap_us,
                w.heals
            );
        }
        let _ = w.r.power_save(w.aid, false);
        if let Some(s) = w.s.as_mut()
            && let Some(n) = s.doze_frame(false, &mut w.bufs.out)
        {
            let _ = w.r.send(&w.bufs.out[..n]);
        }
    }

    /// Which commands silence the firmware when frames wait in its ring
    /// (R652; the last run: a channel's two commands, with the ring part
    /// full): each sent as it is, the ring left unread first, then the
    /// driver's own way (the ring flushed).
    #[inline(never)]
    fn full_ring<B: RegisterBus>(out: &mut Log<'_, '_>, w: &mut Wifi<B>) {
        use rp_drv_acx100::cmd;
        let (ch, bss) = (w.bss.channel, w.bss);
        let mut p = || rt::check_in();
        for kind in [
            "nothing sent",
            "ENABLE_TX",
            "ENABLE_RX",
            "both",
            "a setting",
            "JOIN",
            "the driver's tune",
            "the driver's join",
        ] {
            let (mut runs, mut part, mut silent, mut held_at) = (0u32, 0u32, 0u32, [0u16; 9]);
            for unread in [30u32, 60, 100, 140, 45, 80, 120, 160, 70] {
                let _ = w.r.tune(ch);
                w.count(150);
                rt::delay_us(1000 * unread);
                let held = w.r.chip().rx_state(&mut p).map_or(99, |h| h.0);
                let c = w.r.chip();
                let e = match kind {
                    "ENABLE_TX" => c.command(cmd::ENABLE_TX, &[ch], &mut [], 100, &mut p),
                    "ENABLE_RX" => c.command(cmd::ENABLE_RX, &[ch], &mut [], 100, &mut p),
                    "both" => c.enable(ch, &mut p),
                    "a setting" => w.r.share_air(false),
                    "JOIN" => c.join(&bss, &mut p),
                    "the driver's tune" => w.r.tune(ch),
                    "the driver's join" => w.r.join(&bss),
                    _ => Ok(()),
                };
                w.count(300);
                let quiet = e.is_err() || w.count(300) == 0;
                if quiet {
                    held_at[silent as usize] = held;
                    let _ = w.heal();
                }
                runs += 1;
                part += u32::from((1..16).contains(&held));
                silent += u32::from(quiet);
            }
            let _ = writeln!(
                out,
                "  {kind}: silent {silent} of {runs} ({part} with the ring part full); held when it was: {:?}",
                &held_at[..silent as usize]
            );
        }
    }

    /// Every other channel listened to for a beacon interval while joined:
    /// the access point told we doze (it keeps our frames), one channel,
    /// then back for as long. What was heard, and whether the link holds.
    #[inline(never)]
    fn look_round<B: RegisterBus>(out: &mut Log<'_, '_>, w: &mut Wifi<B>) {
        let home = w.bss.channel;
        let (mut beacons, mut errs) = (0u32, 0u32);
        let t = clock_us();
        for ch in (1..=board::CHANNELS).filter(|&c| c != home) {
            if let Some(s) = w.s.as_mut()
                && let Some(n) = s.doze_frame(true, &mut w.bufs.out)
            {
                let _ = w.r.send(&w.bufs.out[..n]);
            }
            // the frame gone before the channel changes
            w.serve(10, &mut |_| false, &mut || {});
            let e =
                w.r.listen(ch, 110_000, clock_us, &mut w.bufs.rx, &mut |_, _| {
                    beacons += 1;
                });
            let back = w.r.tune(home);
            errs += u32::from(e.is_err()) + u32::from(back.is_err());
            if let Some(s) = w.s.as_mut()
                && let Some(n) = s.doze_frame(false, &mut w.bufs.out)
            {
                let _ = w.r.send(&w.bufs.out[..n]);
            }
            w.serve(100, &mut |_| false, &mut || {});
        }
        let _ = writeln!(
            out,
            "  a look round while joined: {beacons} beacons on the other channels, {errs} refusals, in {} ms; still up {}",
            (clock_us() - t) / 1000,
            w.s.as_ref().is_some_and(Session::up)
        );
        w.pings(out, "after it", 20);
    }

    /// TI's script, read already, as `bring_up_on` asks for it.
    struct Read<'a>(&'a [u8]);

    impl rp_bt::bonds::Keep for Read<'_> {
        fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize> {
            if path != SCRIPT || self.0.is_empty() {
                return None;
            }
            buf.get_mut(..self.0.len())?.copy_from_slice(self.0);
            Some(self.0.len())
        }
        fn write(&mut self, _: &str, _: &[u8]) -> bool {
            false
        }
    }

    /// Steps 8 to 10, with Wi-Fi joined beside it where it is.
    #[inline(never)]
    fn bluetooth<B: RegisterBus>(
        out: &mut Log<'_, '_>,
        gpio: &mut BoardGpio,
        cpld: &mut rp_bt_x51v::BoardCpld,
        (script, room): (&[u8], &mut [u8]),
        mut w: Option<&mut Wifi<B>>,
    ) {
        out.step(8, "Bluetooth up, the air shared");
        if rp_bt_x51v::powered(cpld) {
            rp_bt_x51v::power_down(gpio, cpld);
        }
        let t = clock_us();
        let Some(port) = port_up(out, gpio, cpld, script, room) else {
            let _ = writeln!(out, "  Bluetooth didn't come up");
            return;
        };
        let _ = writeln!(out, "  up and set up in {} ms", (clock_us() - t) / 1000);
        if let Some(w) = w.as_deref_mut() {
            // its ring went unread while Bluetooth started
            w.serve(200, &mut |_| false, &mut || {});
            shared(out, port, w);
        }
        out.step(9, "Bluetooth's send queue, by its own loopback");
        loopback(out, port, w.as_deref_mut());
        out.step(10, "three searches");
        for k in 1..=3 {
            let mut hunt = Hunt::default();
            let t = clock_us();
            let asked = hunt.start(port, 4);
            while !hunt.over && clock_us() - t < 8_000_000 {
                match w.as_deref_mut() {
                    Some(w) => {
                        w.serve(10, &mut |_| false, &mut || hunt.pump(port));
                    }
                    None => {
                        hunt.pump(port);
                        rt::delay_us(5_000);
                    }
                }
                rt::check_in();
            }
            let _ = writeln!(
                out,
                "  search {k}: asked {asked}, status {:?}, {} answers from {} devices, {} in {} ms",
                hunt.status,
                hunt.answers,
                hunt.devices,
                if hunt.over { "ended" } else { "NO END" },
                (clock_us() - t) / 1000
            );
        }
        let _ = writeln!(
            out,
            "  sends stuck {}, held {} ms by CTS, wakes past CTS {}, sleep bytes {}",
            port.stuck, port.held_ms, port.cts_wakes, port.slept
        );
        port.finish_sends();
    }

    /// The radio up, its port in its own room: the steps after it run deep
    /// (the stack rule).
    #[inline(never)]
    fn port_up(
        out: &mut Log<'_, '_>,
        gpio: &mut BoardGpio,
        cpld: &mut rp_bt_x51v::BoardCpld,
        script: &[u8],
        room: &mut [u8],
    ) -> Option<&'static mut Uart> {
        let port = bring_up_on(out, 5, gpio, cpld, room, Power::Up, Some(&mut Read(script)))?;
        PORT.put_with(|| port)
    }

    /// An inquiry: its answers counted, nobody named or called.
    #[derive(Default)]
    struct Hunt {
        status: Option<u8>,
        answers: u32,
        devices: usize,
        seen: [u32; 32],
        over: bool,
    }

    impl Hunt {
        /// An inquiry of `len` x 1.28 s asked for.
        fn start(&mut self, port: &mut Uart, len: u8) -> bool {
            let mut c = [0u8; 16];
            rp_drv_brf6150::command(rp_bt::op::INQUIRY, &[0x33, 0x8B, 0x9E, len, 0], &mut c)
                .is_some_and(|n| port.send(&c[..n]).is_ok())
        }

        /// Every event waiting taken.
        fn pump(&mut self, port: &mut Uart) {
            let mut b = [0u8; 260];
            while let Ok(Some(n)) = port.framed(&mut b, 0) {
                self.event(&b[..n]);
            }
        }

        fn event(&mut self, p: &[u8]) {
            match *p {
                [h4::EVENT, hci::EV_COMMAND_STATUS, _, st, _, 0x01, 0x04, ..] => {
                    self.status = Some(st);
                    self.over |= st != 0;
                }
                [h4::EVENT, 0x01, ..] => self.over = true,
                [h4::EVENT, 0x02 | 0x22, _, n, ref rest @ ..] => {
                    for a in rest.as_chunks::<6>().0.iter().take(usize::from(n)) {
                        self.answers += 1;
                        // told apart by a mark kept in memory only
                        let h = a.iter().fold(0x811C_9DC5u32, |h, &b| {
                            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
                        }) | 1;
                        if !self.seen.contains(&h)
                            && let Some(s) = self.seen.iter_mut().find(|s| **s == 0)
                        {
                            *s = h;
                            self.devices += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Wi-Fi's traffic beside Bluetooth, told of each other or not (R673).
    #[inline(never)]
    fn shared<B: RegisterBus>(out: &mut Log<'_, '_>, port: &mut Uart, w: &mut Wifi<B>) {
        let channel = w.bss.channel;
        for (what, hunting, told) in [
            ("Bluetooth idle, neither told", false, false),
            ("Bluetooth idle, both told", false, true),
            ("searching, neither told", true, false),
            ("searching, both told", true, true),
        ] {
            if !w.s.as_ref().is_some_and(Session::up) || now_ms() > RUN_MS {
                let _ = writeln!(out, "  {what}: left out (Wi-Fi not up, or out of time)");
                continue;
            }
            let mut b = [0u8; 64];
            let gemini = ask_with(port, coex::SOFT_GEMINI, &coex::soft_gemini(told), &mut b)
                .map(<[u8]>::len);
            let map = ask_with(
                port,
                coex::SET_AFH_HOST_CLASS,
                &coex::host_map(told.then_some(channel)),
                &mut b,
            )
            .map(<[u8]>::len);
            let combo = w.r.share_air(told);
            if gemini.is_err() || map.is_err() || combo.is_err() {
                let _ = writeln!(
                    out,
                    "  told: Soft Gemini {gemini:?}, the map {map:?}, the combo bit {combo:?}"
                );
            }
            w.serve(100, &mut |_| false, &mut || {});
            let mut hunt = Hunt::default();
            if hunting {
                let _ = hunt.start(port, 8);
            }
            w.traffic(out, what, 4_000, &mut || hunt.pump(port));
            if hunting {
                let _ = writeln!(
                    out,
                    "    the search beside it: status {:?}, {} answers from {} devices",
                    hunt.status, hunt.answers, hunt.devices
                );
                let r = ask(port, rp_bt::op::INQUIRY_CANCEL, &mut b).map(<[u8]>::len);
                if let Err(e) = r {
                    let _ = writeln!(out, "    the search's end: {e:?}");
                }
            }
        }
        let _ = w.r.share_air(true);
    }

    /// HCI's buffer sizes and loopback mode.
    const READ_BUFFER_SIZE: u16 = 0x1005;
    const WRITE_LOOPBACK: u16 = 0x1802;
    /// A music piece's bytes (the BRF6150's longest ACL payload).
    const PIECE: usize = 339;

    /// The send queue measured alone: the radio's local loopback gives
    /// every ACL piece back over the wire, on a connection of its own
    /// making. Nothing goes on the air.
    #[inline(never)]
    fn loopback<B: RegisterBus>(
        out: &mut Log<'_, '_>,
        port: &mut Uart,
        mut w: Option<&mut Wifi<B>>,
    ) {
        let mut b = [0u8; 400];
        let (len, held) = match ask(port, READ_BUFFER_SIZE, &mut b) {
            Ok(&[a, c, _, n, m, ..]) => (
                usize::from(u16::from_le_bytes([a, c])),
                u32::from(u16::from_le_bytes([n, m])),
            ),
            other => {
                let _ = writeln!(out, "  no buffer sizes: {:?}", other.map(<[u8]>::len));
                return;
            }
        };
        // its connections come as events, before the command's own answer or
        // after it: every packet looked at (`ask` drops what comes first,
        // night-radios-0001's "no loopback connection")
        let mut c = [0u8; 8];
        let sent = rp_drv_brf6150::command(WRITE_LOOPBACK, &[1], &mut c)
            .is_some_and(|n| port.send(&c[..n]).is_ok());
        let (mut handle, mut answer, mut links, t) = (None, None, 0u32, clock_us());
        while sent && (handle.is_none() || answer.is_none()) && clock_us() - t < 2_000_000 {
            rt::check_in();
            let Ok(Some(n)) = port.framed(&mut b, 20) else {
                continue;
            };
            match b[..n] {
                [h4::EVENT, 0x0E, _, _, l, h, status, ..]
                    if u16::from_le_bytes([l, h]) == WRITE_LOOPBACK =>
                {
                    answer = Some(status);
                }
                [h4::EVENT, 0x03, _, status, l, h, _, _, _, _, _, _, kind, ..] => {
                    links += 1;
                    if status == 0 && kind == 1 {
                        handle = Some(u16::from_le_bytes([l, h]) & 0x0FFF);
                    }
                }
                _ => {}
            }
        }
        let _ = writeln!(
            out,
            "  the radio holds {held} pieces of {len} bytes; loopback: {answer:?}, {links} connections told, one for data {}",
            handle.is_some()
        );
        match handle {
            Some(handle) if held > 0 => {
                // the other connections' events first
                while let Ok(Some(_)) = port.framed(&mut b, 50) {}
                let piece = len.min(PIECE);
                for look in [0u64, 16, 33] {
                    looped(out, port, w.as_deref_mut(), (handle, piece, held, look));
                }
            }
            _ => {
                let _ = writeln!(out, "  no loopback connection: not measured");
            }
        }
        let off = ask_with(port, WRITE_LOOPBACK, &[0], &mut b).map(<[u8]>::len);
        let reset = ask(port, hci::RESET, &mut b).map(<[u8]>::len);
        let _ = writeln!(out, "  loopback off: {off:?}, reset: {reset:?}");
    }

    /// One pace of [`loopback`]: 4 s of pieces, the loop looking every
    /// `look` ms (0: all the time).
    #[inline(never)]
    fn looped<B: RegisterBus>(
        out: &mut Log<'_, '_>,
        port: &mut Uart,
        mut w: Option<&mut Wifi<B>>,
        (handle, piece, held, look): (u16, usize, u32, u64),
    ) {
        let (mut p, mut b) = ([0u8; PIECE + 5], [0u8; PIECE + 5]);
        let (mut sent, mut back, mut freed, mut wrong) = (0u32, 0u32, 0u32, 0u32);
        port.gap_us = 0;
        let (t, mut wifi_at) = (clock_us(), clock_us());
        let faults = port.tx.as_ref().map_or(0, |t| t.faults);
        let mut stop = false;
        loop {
            let us = clock_us() - t;
            stop |= us > 4_000_000;
            if (stop && back >= sent) || us > 5_000_000 {
                break;
            }
            // what came back, read on while it keeps coming
            while let Ok(Some(n)) = port.framed(&mut b, 1) {
                match b[..n] {
                    [h4::ACL, _, _, _, _, k, ref rest @ ..] => {
                        wrong += u32::from(
                            k != back as u8 || rest.iter().any(|&x| x != k) || n != piece + 5,
                        );
                        back += 1;
                    }
                    [h4::EVENT, 0x13, _, 1, _, _, l, h, ..] => {
                        freed += u32::from(u16::from_le_bytes([l, h]));
                    }
                    _ => {}
                }
                if clock_us() - t > 5_000_000 {
                    break;
                }
            }
            // (a radio that frees by the echo alone sends no such event)
            let done = if freed > 0 { freed } else { back };
            while !stop && sent.saturating_sub(done) < held {
                p[0] = h4::ACL;
                p[1..3].copy_from_slice(&(handle | 0x2000).to_le_bytes());
                p[3..5].copy_from_slice(&(piece as u16).to_le_bytes());
                p[5..5 + piece].fill(sent as u8);
                if port.send(&p[..piece + 5]).is_err() {
                    stop = true;
                    break;
                }
                sent += 1;
            }
            // Wi-Fi's ring looked at as the OS's loop does, and the pace
            let due = look > 0 || clock_us() - wifi_at > 20_000;
            if let Some(w) = w.as_deref_mut()
                && due
            {
                wifi_at = clock_us();
                w.serve(look, &mut |_| false, &mut || {});
            } else if look > 0 {
                rt::delay_us(look as u32 * 1000);
            }
            rt::check_in();
        }
        let us = (clock_us() - t).max(1);
        let _ = writeln!(
            out,
            "  a look every {look} ms: {sent} pieces of {piece} bytes sent, {back} back ({wrong} wrong), {freed} freed by event, {} a second; a queued send waited {} us at most; faults {}",
            u64::from(back) * 1_000_000 / us,
            port.gap_us,
            port.tx.as_ref().map_or(0, |t| t.faults) - faults
        );
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
