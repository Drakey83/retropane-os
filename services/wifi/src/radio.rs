//! The session on the air (ADR-0041 S3b): [`serve`] gives a [`Session`]
//! every finished send, every frame the receive ring holds (drained to
//! empty each call, R3) and the clock, and carries out what it answers;
//! [`Radio`] is the ACX100 as that air, brought up the way `rp-wifistart`
//! proved on the X51v (R569, R652, R655, R657).
//!
//! Rule 5: `serve` is pure over the [`Air`] trait (host-tested with a
//! made-up air); `Radio` is the thin I/O. Nothing here is the X51v's:
//! its pins (the reset, the interrupt line GPIO107, the power bits) and
//! files stay with the program that owns the board.

use rp_drv_acx100::frame::{self, Bss};
use rp_drv_acx100::ratectl::RateCtl;
use rp_drv_acx100::{Error, IRQ_WAKE, Image, Rings, TxArea, Window, cmd, coexist, ie};
use rp_hal_api::RegisterBus;
use rp_net::dhcp::Lease;

use crate::pool::Pool;
use crate::session::{Act, Down, Session};

/// The air a session is served over.
pub trait Air {
    /// `f` onto the air: whether it was taken (the ring full or the chip
    /// refusing: not taken, the session's own retries cover it).
    fn send(&mut self, f: &[u8]) -> bool;
    /// A finished send: whether it was acknowledged. `None`: none finished.
    fn sent(&mut self) -> Option<bool>;
    /// Sends not finished yet.
    fn waiting(&self) -> u16;
    /// The next received frame into `buf`: its length. `None`: the ring is
    /// empty.
    fn take(&mut self, buf: &mut [u8]) -> Option<usize>;
}

/// `f`, the last frame before the power goes, sent and waited for until it
/// and all before it are off the air, while `more` says so (R17). Whether
/// it was acknowledged; `None`: not taken, or time was up.
pub fn send_last<A: Air>(air: &mut A, f: &[u8], more: &mut dyn FnMut() -> bool) -> Option<bool> {
    if !air.send(f) {
        return None;
    }
    let mut acked = None;
    loop {
        while let Some(a) = air.sent() {
            acked = Some(a);
        }
        if air.waiting() == 0 {
            return acked;
        }
        if !more() {
            return None;
        }
    }
}

/// What serving changed, for the program that owns the session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// Joined: the association ID (the firmware's power save needs it).
    Joined(u16),
    /// The address is ours.
    Up(Lease),
    /// The association is over.
    Down(Down),
}

/// What serving hands the program that owns the session, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out<'f> {
    /// A payload for the stack: its ethertype and bytes.
    Payload(u16, &'f [u8]),
    /// What changed.
    Event(Event),
}

/// Data coming in fast enough that the chip shouldn't doze through it.
///
/// Rule 0. Windows Mobile's driver wakes at the fourth frame of a round,
/// whatever its size, so small talk holds the radio awake too
/// (docs/hw/acx100.md "When Windows Mobile's driver dozes"). Ours counts
/// bytes: [`Burst::ENOUGH`] in [`Burst::WINDOW_MS`] is a transfer, which
/// dozing carries at about 1 Mbit/s (893 to 1,043 kbit/s on the X51v,
/// 2026-12-28, the setting On); less than that gets through dozing.
#[derive(Clone, Copy, Default, Debug)]
pub struct Burst {
    from: u64,
    bytes: u32,
    until: u64,
}

impl Burst {
    /// A beacon's interval, about.
    pub const WINDOW_MS: u64 = 100;
    /// Three full frames, 330 kbit/s.
    pub const ENOUGH: u32 = 4_096;
    /// Awake this long after the last of it.
    pub const AFTER_MS: u64 = 300;

    /// `len` bytes of payload came in at `now` (ms).
    pub fn took(&mut self, len: usize, now: u64) {
        if now.saturating_sub(self.from) >= Self::WINDOW_MS {
            (self.from, self.bytes) = (now, 0);
        }
        self.bytes = self.bytes.saturating_add(len as u32);
        if self.bytes >= Self::ENOUGH {
            self.until = now + Self::AFTER_MS;
        }
    }

    /// Whether to stay awake for it.
    #[must_use]
    pub const fn on(&self, now: u64) -> bool {
        now < self.until
    }
}

/// What serving did, counted.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Counts {
    /// Frames taken from the ring.
    pub taken: u32,
    /// Sends the access point acknowledged, and those it never did.
    pub acked: u32,
    /// (see [`Counts::acked`])
    pub unacked: u32,
    /// Frames sent.
    pub sent: u32,
    /// Frames the air didn't take.
    pub refused: u32,
    /// Payloads handed to the stack.
    pub delivered: u32,
    /// Calls that stopped at [`MAX_TAKEN`] with frames still waiting.
    pub full: u32,
}

/// The most frames one call takes: a flood can't keep the clock from
/// being served (the next call, at once, takes the rest).
pub const MAX_TAKEN: u32 = 32;

/// The option word for Bluetooth on the air (`bt_on`) and power save
/// (`doze`).
#[must_use]
pub const fn option_word(bt_on: bool, doze: bool) -> u32 {
    coexist::options(bt_on) | if doze { DOZE_BITS } else { 0 }
}

/// The power block's six bytes, power save `on` or off.
#[must_use]
pub const fn power_block(on: bool) -> [u8; 6] {
    power_block_every(on, 0)
}

/// The power block waking for every `beacons`th beacon (0: each one, as
/// Windows Mobile's).
///
/// R866 (2026-12-18: the headset's music; today-0174/0175: with Wi-Fi
/// joined the A50 fell 343-1,006 ms behind, with Wi-Fi idle 19-94 ms).
/// Dell's driver wakes the chip for every beacon, ten times a second, each
/// wake taking the shared 2.4 GHz air from the headset. The block's first
/// byte is power save's flag (`0x80`) and the wake mode in its low bits,
/// its second byte the interval in beacons (finding: Linux's acx driver,
/// `PS_CFG_WAKEUP_EACH_ITVL` 2 and `acx1xx_ie_powersave_t`; Dell's bytes
/// `80 00 01 1E` agree with it as "every beacon, interval 0"). Ours wakes
/// every `beacons`th while the headset plays music Wi-Fi isn't carrying:
/// the access point keeps our frames for the listen interval agreed at the
/// join (`rp_drv_acx100::join::LISTEN`, 10), so nothing is lost, and the
/// air is the headset's nine wakes in ten more often.
#[must_use]
pub const fn power_block_every(on: bool, beacons: u8) -> [u8; 6] {
    let mode = if beacons > 0 { 0x82 } else { 0x80 };
    [
        if on { mode } else { 0 },
        if on { beacons } else { 0 },
        1,
        0x1E,
        0,
        0,
    ]
}

/// Carries out the act [`Session::start`] answered (`out` as it wrote
/// it): the first frame of the join onto the air.
pub fn first<A: Air>(
    air: &mut A,
    a: Act,
    out: &[u8],
    to: &mut dyn FnMut(Out<'_>),
    counts: &mut Counts,
) {
    carry(air, a, (&[], out), to, counts);
}

/// Serves `s` once at `now` (ms, the session's clock): every finished send, then the ring to
/// empty (at most [`MAX_TAKEN`]), then the clock. `rx` holds a received
/// frame, `out` what is sent; `to` takes each payload for the stack and
/// each event, in the order they happened.
#[inline(never)]
pub fn serve<A: Air>(
    air: &mut A,
    s: &mut Session<'_>,
    now: u64,
    (rx, out): (&mut [u8], &mut [u8]),
    to: &mut dyn FnMut(Out<'_>),
    counts: &mut Counts,
) {
    while let Some(acked) = air.sent() {
        if acked {
            counts.acked = counts.acked.wrapping_add(1);
        } else {
            counts.unacked = counts.unacked.wrapping_add(1);
        }
        let a = s.on_sent(acked, now, out);
        carry(air, a, (&[], out), to, counts);
    }
    let mut n = 0;
    loop {
        if n == MAX_TAKEN {
            counts.full += 1;
            break;
        }
        let Some(len) = air.take(rx) else { break };
        n += 1;
        counts.taken += 1;
        let cap = rx.len();
        let f = &mut rx[..len.min(cap)];
        let a = s.on_frame(f, now, out);
        carry(air, a, (f, out), to, counts);
    }
    let a = s.on_tick(now, out);
    carry(air, a, (&[], out), to, counts);
}

/// Carries out `a`: `f` the frame it answered (empty for a send or the
/// clock).
fn carry<A: Air>(
    air: &mut A,
    a: Act,
    (f, out): (&[u8], &[u8]),
    to: &mut dyn FnMut(Out<'_>),
    counts: &mut Counts,
) {
    let mut push = |air: &mut A, b: &[u8]| {
        if air.send(b) {
            counts.sent += 1;
        } else {
            counts.refused += 1;
        }
    };
    match a {
        Act::Send(n) => push(air, &out[..n.min(out.len())]),
        Act::Deliver {
            ethertype,
            at,
            reply,
        } => {
            if let Some(n) = reply {
                push(air, &out[..n.min(out.len())]);
            }
            if let Some(p) = f.get(at) {
                counts.delivered += 1;
                to(Out::Payload(ethertype, p));
            }
        }
        Act::Joined(aid) => to(Out::Event(Event::Joined(aid))),
        Act::Up(l) => to(Out::Event(Event::Up(l))),
        Act::Down(d) => to(Out::Event(Event::Down(d))),
        Act::Wait => {}
    }
}

/// Where a bring-up stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// The chip's ID.
    Id,
    /// The MAC firmware's download and start.
    Start,
    /// The firmware's memory map.
    Map,
    /// The radio's firmware.
    Radio,
    /// The memory and rings laid out.
    Memory,
    /// Our address given to the chip.
    Station,
    /// Back on the network it was on ([`Radio::reload`]).
    Rejoin,
}

/// The firmware's retry limits (settings `0x1005` and `0x1006`): 802.11's
/// dot11ShortRetryLimit; the chip's own gave a join frame up after one
/// missed ACK (wifistart-32).
const RETRIES: u8 = 7;
/// A management frame's rate before the join (1 Mbit/s, the chip's code).
const BASIC_RATE: u8 = 10;
/// The most reclaim-only descriptors passed in one take.
const RECLAIMS: u32 = 64;
/// The most looks at the chip's line for one frame ([`Radio::fetch`]).
const LINE_LOOKS: u32 = 4;
/// [`Radio::flush`]'s looks at the ring before it goes on regardless.
const FLUSH_LOOKS: u32 = 16;

/// Which beacons the chip hands to the host (R1151).
///
/// Rule 0. Windows Mobile's driver shuts every beacon out once associated
/// and leaves a lost network to the firmware; Linux's takes them all, a
/// wake each. Ours shuts them out and opens the filter to its own network's
/// alone, for the one beacon that says the access point is there and how
/// strong, when [`crate::session::Session::beacon_due`] asks: the bars stay
/// live and a lost network is still known in four seconds, for about one
/// frame in 1.4 s where every network's came, and nothing sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Beacons {
    /// Every network's (a scan, a join).
    All,
    /// This network's, until one is heard.
    Ours,
    /// None: joined and quiet.
    None,
}

/// The receive filter's two words: `ours`, this network's frames only
/// (R850's trial), and which beacons.
#[must_use]
pub const fn rx_words(ours: bool, see: Beacons) -> [u16; 2] {
    let [w1, w2] = rp_drv_acx100::scan::RX_FILTER;
    let only = ours || matches!(see, Beacons::Ours);
    [
        if only { w1 | 0x0020 } else { w1 },
        if matches!(see, Beacons::None) {
            rp_drv_acx100::scan::RX_JOINED
        } else {
            w2
        },
    ]
}

/// The ACX100 as a session's [`Air`].
pub struct Radio<B> {
    chip: Window<B>,
    rings: Rings,
    area: TxArea,
    next: u16,
    rate: Option<RateCtl>,
    pause: fn(),
    errors: u32,
    /// Sends finished that went at 1, 2, 5.5 and 11 Mbit/s, and the tries
    /// the access point didn't answer.
    went: ([u32; 4], u32),
    /// The chip's pin direction word as the firmware left it, before
    /// [`setup`] made the light's pin an output (for the log).
    pub oe_was: u32,
    /// Bluetooth on the air (R673's coexistence bit in the option word).
    bt_on: bool,
    /// The firmware's power save on (the option word's bits 0-2).
    dozing: bool,
    /// The beacons each wake while dozing (0: every one).
    every: u8,
    /// The network joined: its access point, and its frames' level, a
    /// running average in 1/16 of the chip's step (0: none heard).
    ap: [u8; 6],
    level: u16,
    /// The receive filter as the chip has it ([`rx_words`]).
    ours: bool,
    see: Beacons,
    /// Frames taken off the chip before anybody asked for them
    /// ([`Radio::fetch`]); without it each is taken as it is asked for.
    pool: Option<Pool>,
}

/// The firmware's power block (setting `0x0002`, Windows Mobile's
/// `FUN_024ef398`): power save's flag (`0x80`), listen interval 0, options
/// 1, hangover 30 (acx100.md, wifistart-96..100).
const POWER_BLOCK: u16 = 0x0002;
/// The association ID's setting (Windows Mobile's `FUN_024f2354`).
const AID: u16 = 0x000A;
/// The option word's power save bits (the firmware's doze mode).
const DOZE_BITS: u32 = 7;

impl<B: RegisterBus> Radio<B> {
    /// Brings the chip in `slot` up as `rp-wifistart` proved it (steps 3-7): the ID,
    /// the MAC firmware (`back` its read-back room), the memory map, the
    /// radio's firmware, the memory and rings, our address `sta`, the
    /// retry limits, Windows Mobile's setup step, and the interrupt line
    /// out for receive, send done, info and restart (R657). `pause` runs
    /// between polls of a command.
    ///
    /// # Errors
    ///
    /// Where it stopped, and the chip's error there; the window is still
    /// in `slot` (a chip that failed to start once is powered off and on
    /// and tried again, not lost until the OS restarts).
    pub fn bring_up(
        slot: &mut Option<Window<B>>,
        images: (&Image<'_>, &Image<'_>),
        back: &mut [u32],
        sta: [u8; 6],
        pause: fn(),
    ) -> Result<Self, (Stage, Error)> {
        let chip = slot.as_mut().ok_or((Stage::Id, Error::Gone))?;
        let (rings, oe_was) = Self::raise(chip, images, back, sta, pause)?;
        let chip = slot.take().ok_or((Stage::Id, Error::Gone))?;
        Ok(Self {
            area: TxArea::new(&rings),
            chip,
            rings,
            next: 0,
            rate: None,
            pause,
            errors: 0,
            went: ([0; 4], 0),
            bt_on: false,
            dozing: false,
            every: 0,
            oe_was,
            ap: [0; 6],
            level: 0,
            ours: false,
            see: Beacons::All,
            pool: None,
        })
    }

    /// Frames kept in `pool` from now on.
    pub fn keep_in(&mut self, pool: Pool) {
        self.pool = Some(pool);
    }

    /// The pool, for its counts.
    #[must_use]
    pub fn pool(&self) -> Option<&Pool> {
        self.pool.as_ref()
    }

    /// The pool given back (the chip's power going down).
    pub fn pool_back(&mut self) -> Option<Pool> {
        self.pool.take()
    }

    /// Every frame waiting on the chip into the pool, for a thread woken by
    /// the chip's line, whatever the loop is doing: how many. Nothing is
    /// opened or answered here.
    ///
    /// Each reason the line stays low for is taken before this returns
    /// ([`Window::line_more`]), so the next frame makes it fall again; at
    /// most `most` frames a call, so a flood can't hold the processor (the
    /// caller comes back for the rest). A full pool leaves the rest on the
    /// chip, for the loop.
    pub fn fetch(&mut self, most: u32) -> u32 {
        let mut n = 0;
        while n < most && self.fetch_one() {
            n += 1;
        }
        n
    }

    /// One frame into the pool; whether there was one and room for it.
    fn fetch_one(&mut self) -> bool {
        let Some(mut pool) = self.pool.take() else {
            return false;
        };
        let mut got = None;
        if let Some(room) = pool.next() {
            // (a bit that comes back by itself is the next look's, not a
            // reason to stay)
            for _ in 0..LINE_LOOKS {
                got = self.from_chip(room);
                let mut p = self.pause;
                if got.is_some() || !self.chip.line_more(&mut p) {
                    break;
                }
            }
        }
        if let Some((n, level)) = got {
            pool.keep(n, level);
        }
        self.pool = Some(pool);
        got.is_some()
    }

    /// The next frame, the pool's oldest first: its length and level.
    fn next_frame(&mut self, buf: &mut [u8]) -> Option<(usize, u8)> {
        match self.pool.as_mut().and_then(|p| p.take(buf)) {
            Some(f) => Some(f),
            None => self.from_chip(buf),
        }
    }

    /// The next frame off the chip itself into `buf`: its length and level.
    /// `None`: none waits.
    #[expect(
        clippy::wrong_self_convention,
        reason = "a frame taken from the chip, not a conversion"
    )]
    fn from_chip(&mut self, buf: &mut [u8]) -> Option<(usize, u8)> {
        let mut p = self.pause;
        for _ in 0..RECLAIMS {
            let f = match self.chip.rx_take(self.rings.rx_desc(self.next), &mut p) {
                Ok(Some(f)) => f,
                Ok(None) => return None,
                Err(_) => {
                    self.errors += 1;
                    return None;
                }
            };
            let n = if f.len == 0 {
                0
            } else {
                self.chip.rx_frame(&f, buf, &mut p).unwrap_or(0)
            };
            let _ = self.chip.rx_give_back(&f, &mut p);
            self.next = (self.next + 1) % self.rings.rx_n;
            if n > 0 {
                return Some((n, f.signal));
            }
        }
        None
    }

    /// The pool emptied: its frames are another channel's or a chip's that
    /// has forgotten them.
    fn forget(&mut self) {
        if let Some(p) = self.pool.as_mut() {
            p.clear();
        }
    }

    /// The chip started again under the association it held (its firmware
    /// restarted itself, [`Radio::restarted`]): brought up as at first,
    /// back on `bss`'s channel and JOINed to it, Bluetooth's coexistence
    /// as it was. The keys, their packet numbers and the address live on
    /// the host, so the session goes on with no handshake (the X51v,
    /// wifistart-85..90: 359 ms, the same address). Awake after it: the
    /// caller tells the access point so
    /// ([`crate::session::Session::doze_frame`]) and dozes again when it
    /// likes. Sends under way are lost, as on the air.
    ///
    /// # Errors
    ///
    /// Where it stopped, and the chip's error there.
    #[inline(never)]
    pub fn reload(
        &mut self,
        images: (&Image<'_>, &Image<'_>),
        back: &mut [u32],
        sta: [u8; 6],
        bss: Option<&Bss>,
    ) -> Result<(), (Stage, Error)> {
        let (rings, _) = Self::raise(&mut self.chip, images, back, sta, self.pause)?;
        self.area = TxArea::new(&rings);
        self.rings = rings;
        self.forget();
        self.next = 0;
        self.dozing = false;
        self.every = 0;
        (self.ours, self.see) = (false, Beacons::All);
        let at = |e| (Stage::Rejoin, e);
        if self.bt_on {
            self.options().map_err(at)?;
        }
        if let Some(b) = bss {
            // the transmitter and receiver on first: JOIN alone sent
            // nothing (wifistart-83)
            self.tune(b.channel).map_err(at)?;
            let mut p = self.pause;
            self.chip.join(b, &mut p).map_err(at)?;
        }
        Ok(())
    }

    /// Our address changed to `sta`, before a [`Radio::join`] (each network
    /// has its own, R888).
    ///
    /// # Errors
    ///
    /// The command refused: the chip answers for the address it had.
    pub fn station(&mut self, sta: [u8; 6]) -> Result<(), Error> {
        let mut p = self.pause;
        self.chip.station_id(sta, &mut p)
    }

    /// Whether the firmware restarted itself, or the chip has gone
    /// ([`Window::restarted`]): [`Radio::reload`] is due.
    pub fn restarted(&mut self) -> bool {
        self.chip.restarted()
    }

    /// The joined access point's level now (the chip's byte), averaged over
    /// its last frames; `None` before one is heard.
    #[must_use]
    pub fn level(&self) -> Option<u8> {
        (self.level > 0).then_some((self.level / 16) as u8)
    }

    /// The bring-up itself: the rings laid, and the chip's pin direction
    /// word as it was.
    fn raise(
        chip: &mut Window<B>,
        (mac, radio): (&Image<'_>, &Image<'_>),
        back: &mut [u32],
        sta: [u8; 6],
        pause: fn(),
    ) -> Result<(Rings, u32), (Stage, Error)> {
        let mut p = pause;
        chip.check_id().map_err(|e| (Stage::Id, e))?;
        chip.start(mac, back, &mut p)
            .map_err(|e| (Stage::Start, e))?;
        let map = chip.memory_map(&mut p).map_err(|e| (Stage::Map, e))?;
        chip.upload_radio(map.code_end, radio, back, &mut p)
            .map_err(|e| (Stage::Radio, e))?;
        let rings = chip.bring_up(&mut p).map_err(|e| (Stage::Memory, e))?;
        chip.station_id(sta, &mut p)
            .map_err(|e| (Stage::Station, e))?;
        for setting in [0x1005u16, 0x1006] {
            let mut q = [0u8; 6];
            q[..2].copy_from_slice(&setting.to_le_bytes());
            q[2..4].copy_from_slice(&2u16.to_le_bytes());
            q[4] = RETRIES;
            // a refusal leaves the chip's own limit: joins take longer
            let _ = chip.command(cmd::CONFIGURE, &q, &mut [], 100, &mut p);
        }
        let oe_was = setup(chip, &mut p);
        chip.wait_for_interrupts(true);
        chip.interrupts_out(IRQ_WAKE);
        Ok((rings, oe_was))
    }

    /// Listens on `channel` for `us` (`clock` in us), giving `heard` every
    /// network a beacon or probe answer names and its level (the chip's
    /// byte, [`rp_drv_acx100::level_dbm`]). `buf` holds a frame.
    ///
    /// # Errors
    ///
    /// The channel not taken.
    pub fn listen(
        &mut self,
        channel: u8,
        us: u64,
        clock: fn() -> u64,
        buf: &mut [u8],
        heard: &mut dyn FnMut(&Bss, u8),
    ) -> Result<(), Error> {
        self.tune(channel)?;
        let t0 = clock();
        while clock().wrapping_sub(t0) < us {
            if self.hear(buf, heard)? == 0 {
                (self.pause)();
            }
        }
        Ok(())
    }

    /// Bluetooth on the air beside this radio, or not (R673): the
    /// firmware's option word with its combo mode bit (Windows Mobile's
    /// driver sets it the same way on Bluetooth's open and close events,
    /// docs/hw/acx100.md "Sharing the air"), so the ACX100 yields to the
    /// BRF6150's signal on their coexistence lines.
    ///
    /// # Errors
    ///
    /// The chip's, the word unchanged.
    pub fn share_air(&mut self, bt_on: bool) -> Result<(), Error> {
        self.bt_on = bt_on;
        self.options()
    }

    /// The option word as the radio holds it: Bluetooth's coexistence bit
    /// and the doze bits together, so neither drops the other.
    fn options(&mut self) -> Result<(), Error> {
        let word = option_word(self.bt_on, self.dozing);
        self.setting(ie::FEATURE_CONFIG, &word.to_le_bytes())
    }

    /// Firmware setting `ie` to `body` (12 bytes at most).
    #[inline(never)]
    fn setting(&mut self, ie: u16, body: &[u8]) -> Result<(), Error> {
        let mut p = self.pause;
        let mut q = [0u8; 16];
        let n = body.len().min(12);
        q[..2].copy_from_slice(&ie.to_le_bytes());
        q[2..4].copy_from_slice(&(n as u16).to_le_bytes());
        q[4..4 + n].copy_from_slice(&body[..n]);
        self.chip
            .command(cmd::CONFIGURE, &q[..4 + n], &mut [], 100, &mut p)
            .map(|_| ())
    }

    /// The firmware's power save on or off for association `aid`
    /// (wireless.md "Power save"; wifistart-96..106 proved the three
    /// settings: the option bits alone dozed but lost frames). The access
    /// point is told by the caller's null-data frame
    /// ([`crate::session::Session::doze_frame`]) after this.
    ///
    /// # Errors
    ///
    /// The chip's: the mode is recorded as asked all the same, so a
    /// refusal is said once and not asked again every tick (a doze that
    /// failed to end still passes frames, its replies a beacon late).
    pub fn power_save(&mut self, aid: u16, on: bool) -> Result<(), Error> {
        self.power_save_every(aid, on, 0)
    }

    /// [`Radio::power_save`] waking every `beacons`th beacon while on
    /// ([`power_block_every`]).
    ///
    /// # Errors
    ///
    /// The chip's.
    pub fn power_save_every(&mut self, aid: u16, on: bool, beacons: u8) -> Result<(), Error> {
        self.dozing = on;
        self.every = if on { beacons } else { 0 };
        self.setting(AID, &aid.to_le_bytes())?;
        self.setting(POWER_BLOCK, &power_block_every(on, beacons))?;
        self.options()
    }

    /// The beacons each wake while dozing (0: every one).
    #[must_use]
    pub fn every(&self) -> u8 {
        self.every
    }

    /// R850's trial: the receive filter to our network only (the first
    /// word's `0x0020`, kept to our network in wifistart-124) or the
    /// firmware's own (`rp_drv_acx100::scan::RX_FILTER`).
    ///
    /// # Errors
    ///
    /// The chip's.
    #[inline(never)]
    pub fn rx_ours_only(&mut self, on: bool) -> Result<(), Error> {
        self.filter(on, self.see)
    }

    /// Which beacons reach the host from now on (nothing sent to the chip
    /// when it is so already).
    ///
    /// # Errors
    ///
    /// The chip's: what was asked is recorded all the same, so a refusal
    /// isn't asked again every pass.
    pub fn beacons(&mut self, see: Beacons) -> Result<(), Error> {
        if self.see == see {
            return Ok(());
        }
        self.filter(self.ours, see)
    }

    fn filter(&mut self, ours: bool, see: Beacons) -> Result<(), Error> {
        (self.ours, self.see) = (ours, see);
        let [a, b] = rx_words(ours, see).map(u16::to_le_bytes);
        self.setting(rp_drv_acx100::ie::RX_CONFIG, &[a[0], a[1], b[0], b[1]])
    }

    /// Whether the firmware's power save is on.
    #[must_use]
    pub fn dozing(&self) -> bool {
        self.dozing
    }

    /// The receiver on `channel`, listening (the start of a scan's dwell:
    /// [`Radio::hear`] then takes what it hears without waiting).
    ///
    /// # Errors
    ///
    /// The channel not taken.
    pub fn tune(&mut self, channel: u8) -> Result<(), Error> {
        self.flush()?;
        // a scan and a join need every network's beacons
        self.beacons(Beacons::All)?;
        let mut p = self.pause;
        self.chip.enable(channel, &mut p)
    }

    /// Every frame the receive ring holds now, never waiting: `heard`
    /// given each network a beacon or probe answer names, and its level.
    /// How many frames were taken (an OS's scan calls this from its loop
    /// while the screen keeps drawing, rule 0: Windows Mobile's scan held
    /// its caller for the whole dwell).
    ///
    /// # Errors
    ///
    /// The chip's error reading the ring.
    pub fn hear(&mut self, buf: &mut [u8], heard: &mut dyn FnMut(&Bss, u8)) -> Result<u32, Error> {
        let was = self.errors;
        let mut n = 0;
        while n < RECLAIMS {
            let Some((len, level)) = self.next_frame(buf) else {
                break;
            };
            n += 1;
            if let Ok(b) = frame::parse_bss(&buf[..len]) {
                heard(&b, level);
            }
        }
        if n == 0 && self.errors != was {
            return Err(Error::Gone);
        }
        Ok(n)
    }

    /// Every frame waiting given back unread, and the chip left a moment to
    /// take the descriptors again: before a channel's commands and a JOIN,
    /// whose frames are the last channel's anyway. Those commands with the
    /// ring part full left the firmware silent after 32 frames more (the
    /// X51v 2026-12-25, night-radios-rp-radios-2: 3 of 12 as sent, with 4,
    /// 12 and 14 of 16 held; none of 12 flushed first; every join that
    /// failed that night had 43 ms of frames waiting). How many there were.
    ///
    /// # Errors
    ///
    /// The chip's error reading the ring.
    pub fn flush(&mut self) -> Result<u32, Error> {
        self.forget();
        let mut p = self.pause;
        let mut n = 0;
        for _ in 0..FLUSH_LOOKS {
            while n < 4 * RECLAIMS
                && let Some(f) = self.chip.rx_take(self.rings.rx_desc(self.next), &mut p)?
            {
                let _ = self.chip.rx_give_back(&f, &mut p);
                self.next = (self.next + 1) % self.rings.rx_n;
                n += 1;
            }
            if self.chip.rx_state(&mut p)? == (0, 0) {
                break;
            }
            p();
        }
        Ok(n)
    }

    /// JOIN `bss` (the firmware follows it from here); its management
    /// frames go at 1 Mbit/s until [`Radio::joined`].
    ///
    /// # Errors
    ///
    /// The command refused.
    pub fn join(&mut self, bss: &Bss) -> Result<(), Error> {
        self.rate = None;
        (self.ap, self.level) = (bss.bssid, 0);
        self.flush()?;
        let mut p = self.pause;
        self.chip.join(bss, &mut p)
    }

    /// Joined `bss`: data frames from here at the rate chooser's pick
    /// (R655 (2); `seed` varies its sampling order).
    pub fn joined(&mut self, bss: &Bss, seed: u32) {
        self.rate = Some(RateCtl::new(bss.rates, bss.cap & 0x20 != 0, seed));
    }

    /// Whether the chip is told Bluetooth is on the air.
    #[must_use]
    pub const fn bt_on_air(&self) -> bool {
        self.bt_on
    }

    /// Sends finished at 1, 2, 5.5 and 11 Mbit/s so far, and the tries not
    /// answered: what a slow round was made of.
    #[must_use]
    pub const fn went(&self) -> ([u32; 4], u32) {
        self.went
    }

    /// The chip errors met serving (a take or a send).
    #[must_use]
    pub fn errors(&self) -> u32 {
        self.errors
    }

    /// The chip, for what this doesn't cover (power save, measures).
    pub fn chip(&mut self) -> &mut Window<B> {
        &mut self.chip
    }

    /// The chip's window given back (its power going down: the OS keeps
    /// the window for the next power-up).
    pub fn into_chip(self) -> Window<B> {
        self.chip
    }
}

impl<B: RegisterBus> Air for Radio<B> {
    fn send(&mut self, f: &[u8]) -> bool {
        let (rate, short) = self
            .rate
            .as_mut()
            .map_or((BASIC_RATE, false), |c| (c.pick(f.len()), c.short()));
        let mut p = self.pause;
        match self.chip.tx_send(&mut self.area, f, rate, short, &mut p) {
            Ok(taken) => taken,
            Err(_) => {
                self.errors += 1;
                false
            }
        }
    }

    fn waiting(&self) -> u16 {
        self.area.in_flight()
    }

    fn sent(&mut self) -> Option<bool> {
        let mut p = self.pause;
        match self.chip.tx_done(&mut self.area, &mut p) {
            Ok(Some(d)) => {
                let acked = d.result[0] == 0;
                if let Some(n) = [10, 20, 55, 110]
                    .iter()
                    .position(|&r| r == d.rate)
                    .and_then(|i| self.went.0.get_mut(i))
                {
                    *n = n.wrapping_add(1);
                }
                self.went.1 = self.went.1.wrapping_add(u32::from(d.result[1]));
                if let Some(c) = self.rate.as_mut() {
                    c.report(d.asked, acked, d.result[1], d.rate);
                }
                Some(acked)
            }
            Ok(None) => None,
            Err(_) => {
                self.errors += 1;
                None
            }
        }
    }

    fn take(&mut self, buf: &mut [u8]) -> Option<usize> {
        let (n, signal) = self.next_frame(buf)?;
        if signal > 0 && buf.get(10..16) == Some(&self.ap[..]) {
            self.level = averaged(self.level, signal, self.see != Beacons::All);
        }
        Some(n)
    }
}

/// `level` (1/16 steps, 0: none yet) with one more frame's `signal`: an
/// eighth of the way there, so one frame's fade doesn't move the bars and
/// a walk across a room does within a second of beacons. `few`: a beacon
/// every 1.4 s is all there is, so each counts half.
const fn averaged(level: u16, signal: u8, few: bool) -> u16 {
    let s = signal as u16 * 16;
    if level == 0 {
        s
    } else if few {
        level.midpoint(s)
    } else {
        level - level / 8 + s / 8
    }
}

/// Windows Mobile's setup step (`FUN_024f0330`, as `rp-wifistart` runs
/// it): the option word (host crypto, combo mode off), `0x194 = 0x60`,
/// and with the EEPROM's byte 3 at 3, `0x288` bit 24 and `0x298` bit 9.
///
/// Then the green light (R738). Rule 0: Windows Mobile's driver never
/// touches the chip's pin direction (no write of `0x290` in it) and no
/// Dell driver drives a radio light, so the light there is whatever the
/// firmware's blink reaches. Ours makes sure it reaches it: the pin the
/// firmware blinks (`rp_drv_acx100::reg::LIGHT`) is made an output if the chip left it
/// an input, that pin alone, and the word as it was is given back for
/// the log, so one run says whether that was the cause.
fn setup<B: RegisterBus>(chip: &mut Window<B>, pause: &mut dyn FnMut()) -> u32 {
    chip.write(0x254, 3);
    chip.write(0x250, 2);
    let mut n = 0;
    while chip.read(0x250) & 2 != 0 && n < 10_000 {
        n += 1;
    }
    let ee3 = (n < 10_000).then(|| chip.read(0x258) & 0xFF);
    let mut q = [0u8; 8];
    q[..2].copy_from_slice(&ie::FEATURE_CONFIG.to_le_bytes());
    q[2..4].copy_from_slice(&4u16.to_le_bytes());
    q[4..8].copy_from_slice(&coexist::options(false).to_le_bytes());
    let _ = chip.command(cmd::CONFIGURE, &q, &mut [], 100, pause);
    chip.write(0x194, 0x60);
    if ee3 == Some(3) {
        let v = chip.read(0x288);
        chip.write(0x288, v | 0x0100_0000);
        let v = chip.read(0x298);
        chip.write(0x298, v | 0x200);
    }
    chip.light_out()
}

#[cfg(test)]
#[path = "radio_tests.rs"]
mod tests;
